//! Pre-registration Brother Editor Lite switching and post-switch re-enumeration probing,
//! bound to `(conn_id, identity_version)` via [`PreRegCandidateToken`] so any mid-flight device
//! change or session reconnect aborts cleanly before sending frames or registering a printer.

use super::{
    PROBE_RPC_TIMEOUT, SWITCH_EL_RPC_TIMEOUT, default_media_width, probe_and_align_width,
    short_error_text, waiting_print_channels_for_agent,
};
use crate::{
    AppState,
    agent::{
        auto_printer_name, channels,
        concurrency::{AgentSlotGuard, DEFAULT_AUTO_PROBE_WAIT},
        hub::PreRegCandidateToken,
        is_agent_usb_model, store as agent_store,
    },
    model::PrinterInput,
    models,
};
use anyhow::{Result, bail};
use lp_agent_proto::{
    AgentEndpoint, DeviceProbeRequest, MessageBody, SwitchEditorLiteRequest, TransportKind,
};

/// Automatically switches a Brother device out of Editor Lite mode using an already-bound
/// [`PreRegCandidateToken`] captured when the candidate was observed.
pub(crate) async fn auto_switch_editor_lite_with_token(
    state: &AppState,
    agent_id: &str,
    token: PreRegCandidateToken,
) -> Result<Option<String>> {
    let device_key = token.device_key().to_owned();
    let Ok(slot_guard) = state
        .agents
        .acquire_auto_probe_slot(
            agent_id,
            None,
            &device_key,
            TransportKind::Usb,
            None,
            DEFAULT_AUTO_PROBE_WAIT,
            || {
                let waiting = waiting_print_channels_for_agent(state, agent_id);
                state.agents.background_poll_must_yield(
                    agent_id,
                    TransportKind::Usb,
                    None,
                    &waiting,
                )
            },
        )
        .await
    else {
        state
            .agents
            .clear_editor_lite_attempt(agent_id, &device_key);
        return Ok(None);
    };
    switch_editor_lite_inner(state, agent_id, token, slot_guard).await
}

/// Automatically switches a Brother device out of Editor Lite mode (issuing a fresh candidate
/// token from the current live session first).
pub async fn auto_switch_editor_lite(
    state: &AppState,
    agent_id: &str,
    device_key: &str,
) -> Result<Option<String>> {
    let Some(token) =
        state
            .agents
            .issue_prereg_token(agent_id, None, TransportKind::Usb, device_key, true)
    else {
        return Ok(None);
    };
    auto_switch_editor_lite_with_token(state, agent_id, token).await
}

/// Operator-triggered manual Editor Lite switch: binds the current candidate `(conn_id,
/// identity_version)` before waiting for a concurrency slot, returning `代理繁忙` on capacity
/// saturation or `设备身份已变化，请重试` if the device changes mid-wait.
pub async fn switch_editor_lite_manual(
    state: &AppState,
    agent_id: &str,
    device_key: &str,
) -> Result<Option<String>> {
    let Some(token) =
        state
            .agents
            .issue_prereg_token(agent_id, None, TransportKind::Usb, device_key, true)
    else {
        bail!("设备未连接");
    };
    let slot_guard = state
        .agents
        .acquire_manual_op_slot(agent_id, None, device_key, TransportKind::Usb, None)
        .await
        .map_err(anyhow::Error::new)?;
    switch_editor_lite_inner(state, agent_id, token, slot_guard).await
}

async fn switch_editor_lite_inner(
    state: &AppState,
    agent_id: &str,
    el_token: PreRegCandidateToken,
    slot_guard: Option<AgentSlotGuard>,
) -> Result<Option<String>> {
    let device_key = el_token.device_key().to_owned();
    let req = SwitchEditorLiteRequest {
        device_key: device_key.clone(),
        timeout_ms: Some(15_000),
    };
    let reply = match state
        .agents
        .send_prereg_request(
            &el_token,
            MessageBody::DeviceSwitchEditorLite(req),
            SWITCH_EL_RPC_TIMEOUT,
        )
        .await
    {
        Ok(r) => r,
        Err(err) => {
            state
                .agents
                .set_editor_lite_error(agent_id, &device_key, Some(err.to_string()));
            return Err(err);
        }
    };
    let res = match reply {
        MessageBody::DeviceSwitchEditorLiteResult(r) => r,
        MessageBody::Error(e) => {
            let msg = short_error_text(Some(e.code), Some(&e.message), None);
            state
                .agents
                .set_editor_lite_error(agent_id, &device_key, Some(msg.clone()));
            bail!("{msg}");
        }
        _ => bail!("代理响应无效"),
    };
    if !res.ok {
        let msg = short_error_text(res.error_code, res.error_message.as_deref(), None);
        state
            .agents
            .set_editor_lite_error(agent_id, &device_key, Some(msg.clone()));
        bail!("{msg}");
    }
    state
        .agents
        .set_editor_lite_error(agent_id, &device_key, None);
    let target_key = res.new_device_key.unwrap_or_else(|| device_key.clone());

    // Bind post-switch re-enumeration probe to the SAME live session (`el_token.conn_id()`) and
    // exact target device identity version. If the session reconnected or the candidate changed
    // between switch completion and probing, abort cleanly!
    let Some(post_token) = state
        .agents
        .prepare_editor_lite_post_switch_token(&el_token, &target_key)
    else {
        drop(slot_guard);
        bail!("设备身份已变化，请重试");
    };

    let probe_req = DeviceProbeRequest {
        device_key: target_key.clone(),
        transport: TransportKind::Usb,
        adapter: Some(models::ADAPTER_BROTHER_RASTER.into()),
        model: None,
        timeout_ms: Some(15_000),
        no_connect: false,
    };
    let probe_reply = state
        .agents
        .send_prereg_request(
            &post_token,
            MessageBody::DeviceProbe(probe_req),
            PROBE_RPC_TIMEOUT,
        )
        .await;
    drop(slot_guard);

    if let Ok(MessageBody::DeviceProbeResult(probe_res)) = probe_reply
        && probe_res.ok
    {
        // Re-verify that the candidate did NOT detach, swap, or reconnect while probe was in flight!
        if !state.agents.prereg_token_still_valid(&post_token) {
            bail!("设备身份已变化，请重试");
        }
        let resolved_model = probe_res
            .model_hint
            .as_deref()
            .and_then(|hint| {
                models::find(models::ADAPTER_BROTHER_RASTER, hint)
                    .or_else(|| models::find(models::ADAPTER_BROTHER_QL, hint))
            })
            .or_else(|| {
                probe_res
                    .series_code
                    .zip(probe_res.model_code)
                    .and_then(|(sc, mc)| models::brother_by_status_codes(sc, mc))
            })
            .filter(|m| is_agent_usb_model(m));
        if let Some(model) = resolved_model
            && let Ok(endpoint) = AgentEndpoint::new(agent_id, TransportKind::Usb, &target_key)
        {
            let input = PrinterInput {
                name: auto_printer_name(model.name, &target_key),
                manufacturer: model.manufacturer.to_owned(),
                model: model.name.to_owned(),
                location: String::new(),
                adapter: model.adapter.to_owned(),
                endpoint: endpoint.to_string(),
                web_url: None,
                media_width_mm: default_media_width(model),
                enabled: true,
            };
            if state.config.printer(&input).is_ok()
                && state.agents.prereg_token_still_valid(&post_token)
                && let Ok((printer, _)) = agent_store::auto_register_printer(&state.store, input)
            {
                state.agents.record_editor_lite_switched(
                    agent_id,
                    post_token.conn_id(),
                    &device_key,
                    &target_key,
                    model.manufacturer,
                    model.name,
                    model.adapter,
                );
                let sn = channels::bind_registered_channel(
                    &state.agents,
                    agent_id,
                    TransportKind::Usb,
                    &target_key,
                    &printer.id,
                );
                let ch_key = channels::ChannelKey::from_endpoint(&endpoint);
                let _ = crate::agent::reconcile::record_registered_channel_identity(
                    &state.store,
                    &printer.id,
                    Some(&ch_key),
                    sn.as_deref(),
                );
                let _ = probe_and_align_width(state, &printer).await;
            }
        }
    }
    Ok(Some(target_key))
}
