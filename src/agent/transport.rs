//! Platform-to-agent execution layer: read-only probing, Brother Editor Lite auto-switching,
//! and re-exports of print dispatch and Epson maintenance operations.

#[path = "transport_editor_lite.rs"]
mod editor_lite;
#[path = "transport_families.rs"]
mod families;
#[path = "transport_ops.rs"]
mod ops;
#[path = "transport_print.rs"]
mod print;
#[path = "transport_wifi.rs"]
pub(crate) mod wifi;

pub(crate) use editor_lite::auto_switch_editor_lite_with_token;
pub use editor_lite::{auto_switch_editor_lite, switch_editor_lite_manual};
pub(crate) use families::{auto_probe_fbpl_candidate, default_media_width};
pub use ops::{epson_read_settings, epson_tape_feed, epson_write_settings};
pub use print::{print_legacy, print_legacy_with_slot, print_native, print_native_with_slot};
pub use wifi::{
    is_wifi_direct_disconnected, is_wifi_direct_not_connected_skip, should_skip_background_poll,
    wifi_direct_error_text,
};

use crate::{
    AppState,
    agent::{
        channel_links, channels,
        concurrency::{AgentBusyError, DEFAULT_AUTO_PROBE_WAIT},
        store::{self as agent_store},
    },
    model::{Printer, PrinterInput},
    models,
    polling::observation_key,
    protocol::{brother, device_state::ObservedUpdate, epson},
    worker,
};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use lp_agent_proto::{
    AgentEndpoint, DeviceProbeRequest, ErrorCode, MessageBody, RawStatusFormat, TransportKind,
    WifiDirectHostStatus,
};
use serde_json::{Value, json};
use std::{fmt, time::Duration};

pub(crate) const PROBE_RPC_TIMEOUT: Duration = Duration::from_secs(20);
pub(crate) const SWITCH_EL_RPC_TIMEOUT: Duration = Duration::from_secs(20);

/// Marker error indicating that the agent refused a probe because the device is actively printing.
/// `worker::probe_reserved` preserves the existing cached printer status instead of marking offline.
#[derive(Debug)]
pub struct AgentDeviceBusyPrinting;

impl fmt::Display for AgentDeviceBusyPrinting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("设备正在打印，暂用上次状态")
    }
}

impl std::error::Error for AgentDeviceBusyPrinting {}

pub fn is_busy_printing_error(err: &anyhow::Error) -> bool {
    err.chain()
        .any(|c| c.downcast_ref::<AgentDeviceBusyPrinting>().is_some())
}

pub(crate) fn parse_agent_endpoint(endpoint: &str) -> Result<AgentEndpoint> {
    endpoint.parse().map_err(|e| {
        eprintln!("invalid agent endpoint ({endpoint}): {e}");
        anyhow::anyhow!("代理设备地址无效")
    })
}

pub(crate) fn wifi_host_status_for(
    state: &AppState,
    agent_id: &str,
    transport: TransportKind,
) -> Option<WifiDirectHostStatus> {
    (transport == TransportKind::WifiDirect)
        .then(|| state.agents.wifi_direct_status(agent_id))
        .flatten()
}

pub(crate) fn short_error_text(
    code: Option<ErrorCode>,
    msg: Option<&str>,
    wifi_host_status: Option<WifiDirectHostStatus>,
) -> String {
    if let Some(canonical) = wifi::wifi_direct_error_text(code, wifi_host_status) {
        return canonical.to_owned();
    }
    let fallback = match code {
        Some(ErrorCode::DeviceNotFound | ErrorCode::DeviceDetached) => "设备未连接",
        Some(ErrorCode::DeviceNotSelected) => "设备未选中",
        Some(ErrorCode::DeviceBusyPrinting) => "设备正在打印",
        Some(ErrorCode::DeviceBusyExternal) => "设备忙碌",
        Some(ErrorCode::AgentBusy) => "代理繁忙",
        Some(ErrorCode::DeviceTimeout) => "设备响应超时",
        Some(ErrorCode::DeviceErrorState) => "设备处于异常状态",
        Some(ErrorCode::MediaChanged) => "装载耗材已变化",
        Some(ErrorCode::ModelMismatch) => "设备型号不匹配",
        Some(ErrorCode::EditorLiteActive) => "设备处于精简模式",
        Some(ErrorCode::UnsupportedOperation) => "该设备不支持此操作",
        _ => "代理执行失败",
    };
    match msg.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => {
            crate::error::normalize_user_reason(m, &format!("agent_error(code={code:?})"), fallback)
        }
        None => fallback.to_owned(),
    }
}

/// Read-only status probe through the owning local agent using the active channel (manual /
/// preflight path: connects on demand for Wi-Fi Direct).
pub async fn probe_printer(state: &AppState, printer: &Printer) -> Result<(String, Value)> {
    probe_printer_for_source(state, printer, crate::polling::ProbeSource::Manual).await
}

/// Read-only status probe through the owning local agent respecting `source`:
/// - `Background` sets `no_connect = true` for Wi-Fi Direct so the agent never switches networks.
/// - `Manual` connects on demand with the 30 s Wi-Fi Direct RPC timeout.
pub async fn probe_printer_for_source(
    state: &AppState,
    printer: &Printer,
    source: crate::polling::ProbeSource,
) -> Result<(String, Value)> {
    let channel = channels::resolve_channel(state, printer)?;
    if !state.agents.is_online(&channel.agent_id) {
        bail!("代理离线");
    }
    let is_wifi_direct = channel.transport == TransportKind::WifiDirect;
    let no_connect = is_wifi_direct && source == crate::polling::ProbeSource::Background;
    let req = DeviceProbeRequest {
        device_key: channel.device_key.clone(),
        transport: channel.transport,
        adapter: Some(printer.config.adapter.clone()),
        model: Some(printer.config.model.clone()),
        timeout_ms: Some(if is_wifi_direct {
            wifi::WIFI_DIRECT_PROBE_TIMEOUT_MS
        } else {
            15_000
        }),
        no_connect,
    };
    let rpc_timeout = if is_wifi_direct {
        wifi::WIFI_DIRECT_PROBE_RPC_TIMEOUT
    } else {
        PROBE_RPC_TIMEOUT
    };
    let reply = state
        .agents
        .send_printer_request(&channel, MessageBody::DeviceProbe(req), rpc_timeout)
        .await?;
    let res = match reply {
        MessageBody::DeviceProbeResult(r) => r,
        MessageBody::Error(e) => bail!(
            "{}",
            short_error_text(
                Some(e.code),
                Some(&e.message),
                wifi_host_status_for(state, &channel.agent_id, channel.transport),
            )
        ),
        _ => bail!("代理响应无效"),
    };
    if !res.ok {
        if res.error_code == Some(ErrorCode::DeviceBusyPrinting) {
            return Err(anyhow::Error::new(AgentDeviceBusyPrinting));
        }
        if no_connect
            && matches!(
                res.error_code,
                Some(ErrorCode::DeviceNotFound | ErrorCode::AgentBusy)
            )
            && state
                .agents
                .reported_device(
                    &channel.agent_id,
                    TransportKind::WifiDirect,
                    &channel.device_key,
                )
                .is_some_and(|d| d.online)
        {
            return Err(anyhow::Error::new(wifi::WifiDirectNotConnectedSkip));
        }
        if res.error_code == Some(ErrorCode::AgentBusy) {
            return Err(anyhow::Error::new(AgentBusyError));
        }
        if channel.transport == TransportKind::Usb
            && (res.editor_lite || res.error_code == Some(ErrorCode::EditorLiteActive))
        {
            let s = state.clone();
            let aid = channel.agent_id.clone();
            let key = channel.device_key.clone();
            tokio::spawn(async move {
                let _ = auto_switch_editor_lite(&s, &aid, &key).await;
            });
            bail!("设备处于精简模式");
        }
        if is_wifi_direct && res.error_code == Some(ErrorCode::DeviceTimeout) {
            bail!("连接设备超时");
        }
        bail!(
            "{}",
            short_error_text(
                res.error_code,
                res.error_message.as_deref(),
                wifi_host_status_for(state, &channel.agent_id, channel.transport),
            )
        );
    }
    let b64 = res.raw_status_b64.as_deref().context("缺少设备状态数据")?;
    let raw = STANDARD.decode(b64).context("设备状态编码无效")?;
    decode_probe_observation(
        &printer.config,
        channel.transport,
        &raw,
        res.status_format,
        res.raw_media_chip_b64.as_deref(),
        res.model_hint.as_deref(),
    )
}

pub(crate) fn decode_probe_observation(
    p: &PrinterInput,
    transport: TransportKind,
    raw: &[u8],
    status_format: Option<RawStatusFormat>,
    raw_media_chip_b64: Option<&str>,
    model_hint: Option<&str>,
) -> Result<(String, Value)> {
    match p.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            let status = brother::parse_status_slice(raw)?;
            let (cat, mut cap) = worker::brother_status_observation(status, p)?;
            cap["source"] = json!(match transport {
                TransportKind::BtClassic => "brother_agent_bt",
                TransportKind::Ble => "brother_agent_ble",
                TransportKind::Usb => "brother_agent_usb",
                TransportKind::WifiDirect => "brother_agent_wifi_direct",
            });
            Ok((cat, cap))
        }
        models::ADAPTER_BROTHER_QL2 => crate::agent::brother_ql2::decode_probe_observation(
            p,
            transport,
            raw,
            raw_media_chip_b64,
        ),
        models::ADAPTER_BROTHER_VC500W => {
            crate::agent::brother_vc500w::decode_probe_observation(p, transport, raw, status_format)
        }
        models::ADAPTER_EPSON_LABELWORKS => {
            let mut status = decode_epson_raw(&p.model, raw, model_hint)?;
            if let Some(hint) = model_hint.map(str::trim).filter(|s| !s.is_empty())
                && status.model != hint
            {
                status.model = hint.to_owned();
            }
            let (cat, mut cap) = worker::epson_observation(p, status)?;
            cap["source"] = json!(match transport {
                TransportKind::BtClassic => "epson_agent_bt",
                TransportKind::Ble => "epson_agent_ble",
                TransportKind::Usb => "epson_agent_usb",
                TransportKind::WifiDirect => "epson_agent_wifi_direct",
            });
            Ok((cat, cap))
        }
        models::ADAPTER_BROTHER_QL
        | models::ADAPTER_BROTHER_TDRJ
        | models::ADAPTER_BROTHER_FBPL => {
            families::decode_family_probe_observation(p, transport, raw, status_format, model_hint)
        }
        _ => bail!("该系列暂不支持经代理接入"),
    }
}

pub(crate) fn decode_observed_update(
    printer: &Printer,
    transport: TransportKind,
    raw_b64: &str,
    preserve_model_hint: bool,
) -> Option<ObservedUpdate> {
    let raw = STANDARD.decode(raw_b64).ok()?;
    if printer.config.adapter == models::ADAPTER_BROTHER_QL2 {
        return crate::agent::brother_ql2::decode_observed_update(printer, transport, &raw).ok();
    }
    if printer.config.adapter == models::ADAPTER_BROTHER_VC500W {
        return crate::agent::brother_vc500w::decode_observed_update(printer, transport, &raw).ok();
    }
    let model_hint = (preserve_model_hint
        && printer.config.adapter == models::ADAPTER_BROTHER_FBPL)
        .then(|| printer.capabilities["reported_model"].as_str())
        .flatten();
    let (status, capabilities) =
        decode_probe_observation(&printer.config, transport, &raw, None, None, model_hint).ok()?;
    Some(ObservedUpdate {
        status,
        capabilities,
    })
}

fn decode_epson_raw(
    configured_model: &str,
    raw: &[u8],
    model_hint: Option<&str>,
) -> Result<epson::EpsonStatus> {
    if let Some(hint) = model_hint.map(str::trim).filter(|s| !s.is_empty())
        && models::find(models::ADAPTER_EPSON_LABELWORKS, hint).is_some()
        && let Ok(parsed) = epson::parse_status_for_model(hint, raw)
    {
        return Ok(parsed);
    }
    epson::parse_status_for_model(configured_model, raw)
}

/// Returns the `(transport, adapter_id)` pairs of claimable queued print jobs currently waiting
/// on `agent_id`. Used so background polls and auto-probes yield to waiting print jobs.
pub(crate) fn waiting_print_channels_for_agent(
    state: &AppState,
    agent_id: &str,
) -> Vec<(TransportKind, Option<String>)> {
    let Ok(printer_ids) = state.store.claimable_queued_printer_ids() else {
        return Vec::new();
    };
    if printer_ids.is_empty() {
        return Vec::new();
    }
    let Ok(printers) = state.store.printers() else {
        return Vec::new();
    };
    let manual_links = channel_links::list_all_manual_links(&state.store).unwrap_or_default();
    let identities =
        crate::agent::reconcile::list_all_printer_identities(&state.store).unwrap_or_default();
    let mut out = Vec::new();
    for p in printers {
        if !printer_ids.iter().any(|id| id == &p.id) || !p.config.endpoint.starts_with("agent://") {
            continue;
        }
        if let Ok(ch) = channels::resolve_channel_with_link(
            state,
            &p,
            manual_links.get(&p.id),
            identities.get(&p.id),
        ) && ch.agent_id == agent_id
        {
            out.push((ch.transport, ch.adapter_id));
        }
    }
    out
}

/// Probes an agent printer, automatically aligns its configured tape width to the loaded media
/// when idle, and records the observation into the store and polling registry.
/// For Wi-Fi Direct, this automatic path never forces a Wi-Fi switch (`no_connect = true`).
pub async fn probe_and_align_width(state: &AppState, printer: &Printer) -> Result<()> {
    probe_and_align_width_inner(state, printer, false).await
}

/// Operator-triggered probe and width alignment (allows on-demand Wi-Fi Direct connection).
pub async fn probe_and_align_width_manual(state: &AppState, printer: &Printer) -> Result<()> {
    probe_and_align_width_inner(state, printer, true).await
}

async fn probe_and_align_width_inner(
    state: &AppState,
    printer: &Printer,
    allow_wifi_connect: bool,
) -> Result<()> {
    let gate = state.device_lock(&printer.config.endpoint).await;
    let Ok(_hold) = gate.try_lock_owned() else {
        return Ok(());
    };
    let Some(mut current) = state.store.printer(&printer.id)? else {
        return Ok(());
    };
    let channel = channels::resolve_channel(state, &current)?;
    if !state.agents.is_online(&channel.agent_id) {
        return Ok(());
    }
    let is_wifi_direct = channel.transport == TransportKind::WifiDirect;
    if is_wifi_direct
        && !allow_wifi_connect
        && !state
            .agents
            .is_wifi_direct_connected(&channel.agent_id, &channel.device_key)
    {
        return Ok(());
    }
    let Ok(_slot_guard) = state
        .agents
        .acquire_auto_probe_slot(
            &channel.agent_id,
            Some(&current.id),
            &channel.device_key,
            channel.transport,
            channel.adapter_id.as_deref(),
            DEFAULT_AUTO_PROBE_WAIT,
            || {
                let waiting = waiting_print_channels_for_agent(state, &channel.agent_id);
                state.agents.waiting_print_jobs_compete(
                    &channel.agent_id,
                    channel.transport,
                    channel.adapter_id.as_deref(),
                    &waiting,
                )
            },
        )
        .await
    else {
        return Ok(());
    };
    let no_connect = is_wifi_direct && !allow_wifi_connect;
    let req = DeviceProbeRequest {
        device_key: channel.device_key.clone(),
        transport: channel.transport,
        adapter: Some(current.config.adapter.clone()),
        model: Some(current.config.model.clone()),
        timeout_ms: Some(if is_wifi_direct {
            wifi::WIFI_DIRECT_PROBE_TIMEOUT_MS
        } else {
            15_000
        }),
        no_connect,
    };
    let rpc_timeout = if is_wifi_direct {
        wifi::WIFI_DIRECT_PROBE_RPC_TIMEOUT
    } else {
        PROBE_RPC_TIMEOUT
    };
    let reply = state
        .agents
        .send_printer_request(&channel, MessageBody::DeviceProbe(req), rpc_timeout)
        .await?;
    let MessageBody::DeviceProbeResult(res) = reply else {
        return Ok(());
    };
    if !res.ok {
        if no_connect
            && matches!(
                res.error_code,
                Some(ErrorCode::DeviceNotFound | ErrorCode::AgentBusy)
            )
        {
            return Ok(());
        }
        if !matches!(
            res.error_code,
            Some(ErrorCode::DeviceBusyPrinting | ErrorCode::AgentBusy)
        ) {
            let msg = short_error_text(
                res.error_code,
                res.error_message.as_deref(),
                wifi_host_status_for(state, &channel.agent_id, channel.transport),
            );
            let _ = state
                .store
                .record_poll_observation(&current, "offline", None, Some(msg));
        }
        return Ok(());
    }
    let Some(b64) = res.raw_status_b64.as_deref() else {
        return Ok(());
    };
    let Ok(raw) = STANDARD.decode(b64) else {
        return Ok(());
    };
    let (mut status_name, mut cap) = decode_probe_observation(
        &current.config,
        channel.transport,
        &raw,
        res.status_format,
        res.raw_media_chip_b64.as_deref(),
        res.model_hint.as_deref(),
    )?;

    // Align configured tape width with freshly observed loaded media if idle.
    let reported_width = match current.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            families::brother_reported_align_width(&current.config, &cap)
        }
        models::ADAPTER_BROTHER_QL2 => crate::agent::brother_ql2::reported_continuous_width(&cap),
        models::ADAPTER_BROTHER_VC500W => crate::agent::brother_vc500w::reported_roll_width(&cap),
        models::ADAPTER_EPSON_LABELWORKS => cap["media_width_mm"]
            .as_u64()
            .and_then(|v| u8::try_from(v).ok()),
        other => families::reported_family_width(other, &cap),
    };
    if let Some(w) = reported_width
        && current.config.media_width_mm != Some(w)
        && models::find(&current.config.adapter, &current.config.model)
            .is_some_and(|m| m.widths.contains(&w))
        && let Ok(Some(updated)) = agent_store::align_printer_width_if_idle(
            &state.store,
            &current.id,
            &current.config.target_fingerprint(),
            w,
        )
    {
        current = updated;
        if let Ok((new_status, new_cap)) = decode_probe_observation(
            &current.config,
            channel.transport,
            &raw,
            res.status_format,
            res.raw_media_chip_b64.as_deref(),
            res.model_hint.as_deref(),
        ) {
            status_name = new_status;
            cap = new_cap;
        }
    }

    let _ = state
        .store
        .record_poll_observation(&current, &status_name, Some(cap), None);
    state
        .polling
        .record_activity(&current.config.endpoint, &observation_key(&current), true);
    Ok(())
}

/// Non-blocking print-job slot reservation used inside `Store::claim_with`.
/// Returns `Some(None)` for non-agent or unlimited printers, `Some(Some(guard))` when reserved,
/// and `None` when the agent's constrained concurrency scope is currently saturated.
pub(crate) fn try_claim_agent_print_slot(
    state: &AppState,
    printer: &Printer,
    manual_links: &std::collections::HashMap<String, channel_links::ManualChannelLink>,
    identities: &std::collections::HashMap<String, crate::agent::reconcile::PrinterIdentityView>,
) -> Option<Option<crate::agent::concurrency::AgentSlotGuard>> {
    if !printer.config.endpoint.starts_with("agent://") {
        return Some(None);
    }
    let Ok(ch) = channels::resolve_channel_with_link(
        state,
        printer,
        manual_links.get(&printer.id),
        identities.get(&printer.id),
    ) else {
        return Some(None);
    };
    state
        .agents
        .try_acquire_slot(
            &ch.agent_id,
            crate::agent::concurrency::LeaseKind::PrintJob,
            Some(&printer.id),
            &ch.device_key,
            ch.transport,
            ch.adapter_id.as_deref(),
        )
        .ok()
}

/// Acquires an agent concurrency slot for a background or manual probe.
/// Background polls yield immediately (`Err(AgentBusyError)`) if the scope is full or any print
/// job is waiting for that scope; manual probes wait briefly before returning `AgentBusyError`.
pub(crate) async fn acquire_probe_agent_slot(
    state: &AppState,
    printer: &Printer,
    source: crate::polling::ProbeSource,
) -> std::result::Result<Option<crate::agent::concurrency::AgentSlotGuard>, AgentBusyError> {
    if !printer.config.endpoint.starts_with("agent://") {
        return Ok(None);
    }
    let Ok(ch) = channels::resolve_channel(state, printer) else {
        return Ok(None);
    };
    match source {
        crate::polling::ProbeSource::Background => {
            let waiting = waiting_print_channels_for_agent(state, &ch.agent_id);
            if state.agents.background_poll_must_yield(
                &ch.agent_id,
                ch.transport,
                ch.adapter_id.as_deref(),
                &waiting,
            ) {
                return Err(AgentBusyError);
            }
            state.agents.try_acquire_slot(
                &ch.agent_id,
                crate::agent::concurrency::LeaseKind::BackgroundPoll,
                Some(&printer.id),
                &ch.device_key,
                ch.transport,
                ch.adapter_id.as_deref(),
            )
        }
        crate::polling::ProbeSource::Manual => {
            state
                .agents
                .acquire_manual_op_slot(
                    &ch.agent_id,
                    Some(&printer.id),
                    &ch.device_key,
                    ch.transport,
                    ch.adapter_id.as_deref(),
                )
                .await
        }
    }
}
