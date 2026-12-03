//! Persistent manual linking between one USB printer and one Bluetooth Classic printer on the
//! same local agent, plus candidate discovery and admin HTTP routes.

use crate::{
    AppState,
    agent::{
        channel_links_merge::{
            existing_manual_link_for_bt_tx, existing_manual_link_for_printer_tx, merge_printers_tx,
            pending_job_count_tx,
        },
        channels::{
            ChannelKey, bind_channel_in_session, channels_for_printer_with_link,
            enrich_printer_view_with_context, is_dual_usb_bt_model, is_editor_lite,
        },
        reconcile, store as agent_store, transport,
    },
    error::{ApiResult, AppError},
    model::Printer,
    models,
    store::{Store, audit, load_printer},
};
use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::post,
};
use lp_agent_proto::{AgentEndpoint, IdentificationConfidence, ReportedDevice, TransportKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Persisted manual association binding one Bluetooth Classic channel to an existing USB printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualChannelLink {
    pub printer_id: String,
    pub agent_id: String,
    pub bt_device_key: String,
    pub created_at: i64,
}

/// Linkable opposite-transport candidate returned on `agent://` printer API views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelLinkCandidate {
    pub id: String,
    pub name: String,
    pub transport: TransportKind,
}

/// Schema v9 migration: creates `agent_manual_channel_links` without altering v8 data.
pub(crate) fn initialize(c: &Connection, _schema_version: i32) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_manual_channel_links (
           printer_id TEXT PRIMARY KEY,
           agent_id TEXT NOT NULL,
           bt_device_key TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           UNIQUE(agent_id, bt_device_key)
         );
         CREATE INDEX IF NOT EXISTS agent_manual_channel_links_agent
           ON agent_manual_channel_links(agent_id);",
    )?;
    Ok(())
}

/// Admin routes mounted under the authenticated `/api` router.
pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/printers/{id}/channel-link",
        post(link_channels).delete(unlink_channels),
    )
}

/// Loads all persisted manual channel links keyed by kept USB `printer_id`.
pub(crate) fn list_all_manual_links(store: &Store) -> Result<HashMap<String, ManualChannelLink>> {
    let c = store.lock()?;
    let mut stmt = c.prepare(
        "SELECT printer_id, agent_id, bt_device_key, created_at FROM agent_manual_channel_links",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ManualChannelLink {
            printer_id: r.get(0)?,
            agent_id: r.get(1)?,
            bt_device_key: r.get(2)?,
            created_at: r.get(3)?,
        })
    })?;
    let mut out = HashMap::new();
    for row in rows {
        let link = row?;
        out.insert(link.printer_id.clone(), link);
    }
    Ok(out)
}

/// Looks up the persisted manual Bluetooth link for one `printer_id`, if any.
pub(crate) fn manual_link_for_printer(
    store: &Store,
    printer_id: &str,
) -> Result<Option<ManualChannelLink>> {
    let c = store.lock()?;
    Ok(c.query_row(
        "SELECT printer_id, agent_id, bt_device_key, created_at
         FROM agent_manual_channel_links WHERE printer_id = ?1",
        [printer_id],
        |r| {
            Ok(ManualChannelLink {
                printer_id: r.get(0)?,
                agent_id: r.get(1)?,
                bt_device_key: r.get(2)?,
                created_at: r.get(3)?,
            })
        },
    )
    .optional()?)
}

/// Looks up the persisted USB `printer_id` manually linked to `(agent_id, bt_device_key)`.
pub(crate) fn find_printer_id_for_manual_bt(
    store: &Store,
    agent_id: &str,
    bt_device_key: &str,
) -> Result<Option<String>> {
    let c = store.lock()?;
    Ok(c.query_row(
        "SELECT printer_id FROM agent_manual_channel_links
         WHERE agent_id = ?1 AND bt_device_key = ?2",
        params![agent_id, bt_device_key],
        |r| r.get(0),
    )
    .optional()?)
}

/// Loads all manual BT links for one agent as `bt_device_key -> printer_id`.
pub(crate) fn manual_bt_map_for_agent(
    store: &Store,
    agent_id: &str,
) -> Result<HashMap<String, String>> {
    let c = store.lock()?;
    let mut stmt = c.prepare(
        "SELECT bt_device_key, printer_id FROM agent_manual_channel_links WHERE agent_id = ?1",
    )?;
    let rows = stmt.query_map([agent_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (bt_key, pid) = row?;
        map.insert(bt_key, pid);
    }
    Ok(map)
}

pub(crate) fn delete_link_for_printer_tx(tx: &Connection, printer_id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM agent_manual_channel_links WHERE printer_id = ?1",
        [printer_id],
    )?;
    Ok(())
}

pub(crate) fn delete_links_for_agent_tx(tx: &Connection, agent_id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM agent_manual_channel_links WHERE agent_id = ?1",
        [agent_id],
    )?;
    Ok(())
}

fn live_device_unconfirmed_or_contradicts(
    state: &AppState,
    ep: &AgentEndpoint,
    printer: &Printer,
) -> bool {
    let Some(dev) = state
        .agents
        .reported_device(&ep.agent_id, ep.transport, &ep.device_key)
    else {
        return false;
    };
    if is_editor_lite(&dev) || dev.identification_confidence != IdentificationConfidence::Confirmed
    {
        return true;
    }
    if let Some(ref adapter) = dev.adapter
        && adapter != &printer.config.adapter
    {
        return true;
    }
    if let Some(ref model) = dev.model
        && model != &printer.config.model
    {
        return true;
    }
    false
}

fn is_single_channel_confirmed_candidate(
    state: &AppState,
    printer: &Printer,
    manual_links: &HashMap<String, ManualChannelLink>,
    identities: &HashMap<String, reconcile::PrinterIdentityView>,
) -> Option<AgentEndpoint> {
    if manual_links.contains_key(&printer.id) {
        return None;
    }
    let ep = printer.config.endpoint.parse::<AgentEndpoint>().ok()?;
    if !matches!(ep.transport, TransportKind::Usb | TransportKind::BtClassic) {
        return None;
    }
    if ep.transport == TransportKind::BtClassic
        && manual_links
            .values()
            .any(|l| l.agent_id == ep.agent_id && l.bt_device_key == ep.device_key)
    {
        return None;
    }
    if !is_dual_usb_bt_model(&printer.config.adapter, &printer.config.model) {
        return None;
    }
    let chs = channels_for_printer_with_link(state, printer, None, identities.get(&printer.id));
    if chs.len() != 1 {
        return None;
    }
    if live_device_unconfirmed_or_contradicts(state, &ep, printer) {
        return None;
    }
    Some(ep)
}

/// Computes deterministic link candidates for `printer` from a preloaded printer snapshot.
pub(crate) fn candidates_for_printer(
    state: &AppState,
    printer: &Printer,
    all_printers: &[Printer],
    manual_links: &HashMap<String, ManualChannelLink>,
    identities: &HashMap<String, reconcile::PrinterIdentityView>,
) -> Vec<ChannelLinkCandidate> {
    let Some(ep) = is_single_channel_confirmed_candidate(state, printer, manual_links, identities)
    else {
        return Vec::new();
    };
    let wanted_transport = match ep.transport {
        TransportKind::Usb => TransportKind::BtClassic,
        TransportKind::BtClassic => TransportKind::Usb,
        TransportKind::Ble | TransportKind::WifiDirect => return Vec::new(),
    };
    let mut out = Vec::new();
    for other in all_printers {
        if other.id == printer.id {
            continue;
        }
        if other.config.adapter != printer.config.adapter
            || other.config.model != printer.config.model
        {
            continue;
        }
        let Some(other_ep) =
            is_single_channel_confirmed_candidate(state, other, manual_links, identities)
        else {
            continue;
        };
        if other_ep.agent_id != ep.agent_id || other_ep.transport != wanted_transport {
            continue;
        }
        out.push(ChannelLinkCandidate {
            id: other.id.clone(),
            name: other.config.name.clone(),
            transport: other_ep.transport,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkChannelsInput {
    target_printer_id: String,
}

fn reject_bad(detail: String, user_msg: &str) -> AppError {
    eprintln!("channel link rejected (400): {detail}");
    AppError::bad(user_msg)
}

fn reject_conflict(detail: String, user_msg: &str) -> AppError {
    eprintln!("channel link rejected (409): {detail}");
    AppError::conflict(user_msg)
}

fn validate_pair(
    state: &AppState,
    a: &Printer,
    b: &Printer,
    manual_links: &HashMap<String, ManualChannelLink>,
) -> ApiResult<(Printer, AgentEndpoint, Printer, AgentEndpoint)> {
    let ep_a = a.config.endpoint.parse::<AgentEndpoint>().map_err(|e| {
        reject_bad(
            format!("printer {} endpoint is not agent://: {e}", a.id),
            "只能关联同一代理下的设备",
        )
    })?;
    let ep_b = b.config.endpoint.parse::<AgentEndpoint>().map_err(|e| {
        reject_bad(
            format!("printer {} endpoint is not agent://: {e}", b.id),
            "只能关联同一代理下的设备",
        )
    })?;
    if ep_a.agent_id != ep_b.agent_id {
        return Err(reject_bad(
            format!(
                "printers {} (agent {}) and {} (agent {}) belong to different agents",
                a.id, ep_a.agent_id, b.id, ep_b.agent_id
            ),
            "只能关联同一代理下的设备",
        ));
    }
    if agent_store::ensure_agent_active(&state.store, &ep_a.agent_id).is_err() {
        return Err(reject_bad(
            format!("agent {} is missing or removed", ep_a.agent_id),
            "只能关联同一代理下的设备",
        ));
    }
    let (usb_p, usb_ep, bt_p, bt_ep) = match (ep_a.transport, ep_b.transport) {
        (TransportKind::Usb, TransportKind::BtClassic) => (a.clone(), ep_a, b.clone(), ep_b),
        (TransportKind::BtClassic, TransportKind::Usb) => (b.clone(), ep_b, a.clone(), ep_a),
        (ta, tb) => {
            return Err(reject_bad(
                format!(
                    "printers {} ({ta:?}) and {} ({tb:?}) are not one USB + one BT Classic",
                    a.id, b.id
                ),
                "需一台 USB 与一台蓝牙设备",
            ));
        }
    };

    let model_a = models::find(&usb_p.config.adapter, &usb_p.config.model);
    let model_b = models::find(&bt_p.config.adapter, &bt_p.config.model);
    let (Some(m_usb), Some(m_bt)) = (model_a, model_b) else {
        return Err(reject_bad(
            format!(
                "unconfirmed/unknown model: usb={} ({}/{}), bt={} ({}/{})",
                usb_p.id,
                usb_p.config.adapter,
                usb_p.config.model,
                bt_p.id,
                bt_p.config.adapter,
                bt_p.config.model
            ),
            "仅支持同机型 USB 与蓝牙关联",
        ));
    };
    if m_usb.adapter != m_bt.adapter
        || m_usb.name != m_bt.name
        || !is_dual_usb_bt_model(m_usb.adapter, m_usb.name)
    {
        return Err(reject_bad(
            format!(
                "model mismatch or not dual USB+BT: usb={}/{}, bt={}/{}",
                usb_p.config.adapter, usb_p.config.model, bt_p.config.adapter, bt_p.config.model
            ),
            "仅支持同机型 USB 与蓝牙关联",
        ));
    }
    if live_device_unconfirmed_or_contradicts(state, &usb_ep, &usb_p)
        || live_device_unconfirmed_or_contradicts(state, &bt_ep, &bt_p)
    {
        return Err(reject_bad(
            format!(
                "live device unconfirmed, in editor_lite, or model contradiction: usb={}, bt={}",
                usb_p.id, bt_p.id
            ),
            "设备型号未确认或不一致",
        ));
    }

    let identities = reconcile::list_all_printer_identities(&state.store).unwrap_or_default();
    let usb_channels = channels_for_printer_with_link(
        state,
        &usb_p,
        manual_links.get(&usb_p.id),
        identities.get(&usb_p.id),
    );
    let bt_channels = channels_for_printer_with_link(
        state,
        &bt_p,
        manual_links.get(&bt_p.id),
        identities.get(&bt_p.id),
    );
    if manual_links.contains_key(&usb_p.id)
        || manual_links.contains_key(&bt_p.id)
        || usb_channels.len() > 1
        || bt_channels.len() > 1
    {
        return Err(reject_conflict(
            format!(
                "already dual-channel: usb={} (channels={}), bt={} (channels={})",
                usb_p.id,
                usb_channels.len(),
                bt_p.id,
                bt_channels.len()
            ),
            "该设备已关联 USB 与蓝牙",
        ));
    }
    Ok((usb_p, usb_ep, bt_p, bt_ep))
}

async fn link_channels(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<LinkChannelsInput>,
) -> ApiResult<Json<Value>> {
    let target_id = input.target_printer_id.trim().to_owned();
    if target_id.is_empty() || target_id.len() > 128 {
        return Err(reject_bad(
            format!("invalid target_printer_id for link from {id}"),
            "无效的目标设备",
        ));
    }
    if target_id == id {
        return Err(reject_bad(
            format!("cannot link printer {id} to itself"),
            "不能关联同一台设备",
        ));
    }

    let a = s
        .store
        .printer(&id)?
        .ok_or_else(|| AppError(axum::http::StatusCode::NOT_FOUND, "设备不存在".into()))?;
    let b = s
        .store
        .printer(&target_id)?
        .ok_or_else(|| AppError(axum::http::StatusCode::NOT_FOUND, "设备不存在".into()))?;

    let manual_links = list_all_manual_links(&s.store)?;
    let (usb_p, usb_ep, bt_p, bt_ep) = validate_pair(&s, &a, &b, &manual_links)?;

    // Acquire both per-endpoint locks in deterministic order without blocking.
    let (first_ep, second_ep) = if usb_p.config.endpoint <= bt_p.config.endpoint {
        (&usb_p.config.endpoint, &bt_p.config.endpoint)
    } else {
        (&bt_p.config.endpoint, &usb_p.config.endpoint)
    };
    let first_gate = s.device_lock(first_ep).await;
    let Ok(first_hold) = first_gate.try_lock_owned() else {
        return Err(reject_conflict(
            format!("device lock held on {first_ep} during link"),
            "设备忙碌，请稍后重试",
        ));
    };
    let second_gate = s.device_lock(second_ep).await;
    let Ok(second_hold) = second_gate.try_lock_owned() else {
        drop(first_hold);
        return Err(reject_conflict(
            format!("device lock held on {second_ep} during link"),
            "设备忙碌，请稍后重试",
        ));
    };

    if s.agents.pinned_channel_for_printer(&usb_p.id).is_some()
        || s.agents.pinned_channel_for_printer(&bt_p.id).is_some()
        || s.polling.snapshot_for(&usb_p).in_flight
        || s.polling.snapshot_for(&bt_p).in_flight
    {
        return Err(reject_conflict(
            format!(
                "in-flight print/probe active during link: usb={}, bt={}",
                usb_p.id, bt_p.id
            ),
            "设备忙碌，请稍后重试",
        ));
    }

    // Perform transactional DB merge with fresh re-verification under Store's lock.
    let (kept_usb, absorbed_bt) = {
        let c = s.store.lock()?;
        let cur_usb = load_printer(&c, &usb_p.id)?
            .ok_or_else(|| AppError(axum::http::StatusCode::NOT_FOUND, "设备不存在".into()))?;
        let cur_bt = load_printer(&c, &bt_p.id)?
            .ok_or_else(|| AppError(axum::http::StatusCode::NOT_FOUND, "设备不存在".into()))?;
        if cur_usb.config.endpoint != usb_p.config.endpoint
            || cur_bt.config.endpoint != bt_p.config.endpoint
            || cur_usb.config.adapter != cur_bt.config.adapter
            || cur_usb.config.model != cur_bt.config.model
        {
            return Err(reject_conflict(
                format!(
                    "printer config changed concurrently: usb={}, bt={}",
                    cur_usb.id, cur_bt.id
                ),
                "设备状态已变化，请刷新重试",
            ));
        }
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        if pending_job_count_tx(&tx, &cur_usb.id)? > 0 || pending_job_count_tx(&tx, &cur_bt.id)? > 0
        {
            return Err(reject_conflict(
                format!(
                    "unresolved jobs block link: usb={}, bt={}",
                    cur_usb.id, cur_bt.id
                ),
                "设备有进行中的打印任务",
            ));
        }
        if existing_manual_link_for_printer_tx(&tx, &cur_usb.id)?.is_some()
            || existing_manual_link_for_printer_tx(&tx, &cur_bt.id)?.is_some()
            || existing_manual_link_for_bt_tx(&tx, &bt_ep.agent_id, &bt_ep.device_key)?.is_some()
        {
            return Err(reject_conflict(
                format!(
                    "manual link already exists: usb={}, bt={}",
                    cur_usb.id, cur_bt.id
                ),
                "该设备已关联 USB 与蓝牙",
            ));
        }
        let _counts =
            merge_printers_tx(&tx, &cur_usb, &cur_bt, &usb_ep.agent_id, &bt_ep.device_key)?;
        tx.commit().map_err(anyhow::Error::from)?;
        (cur_usb, cur_bt)
    };

    // Update process-local caches and live agent session while still holding both device locks.
    s.device_settings.merge_printer(
        &absorbed_bt.id,
        &kept_usb.id,
        &kept_usb.config.target_fingerprint(),
    );
    s.polling.remove(&absorbed_bt.config.endpoint);
    let should_probe = rebind_live_session_on_link(
        &s,
        &usb_ep.agent_id,
        &kept_usb.id,
        &absorbed_bt.id,
        &usb_ep.device_key,
        &bt_ep.device_key,
        &kept_usb.status,
    );

    drop(second_hold);
    drop(first_hold);

    if should_probe && kept_usb.config.enabled {
        let state_bg = s.clone();
        let printer_bg = kept_usb.clone();
        tokio::spawn(async move {
            let _ = transport::probe_and_align_width(&state_bg, &printer_bg).await;
        });
    }

    let latest = s.store.printer(&kept_usb.id)?.unwrap_or(kept_usb);
    let all_printers = s.store.printers()?;
    let next_links = list_all_manual_links(&s.store)?;
    let next_identities = reconcile::list_all_printer_identities(&s.store)?;
    let view = enrich_printer_view_with_context(
        &s,
        &latest,
        crate::supplies::with_look(&latest),
        &all_printers,
        &next_links,
        &next_identities,
    );
    Ok(Json(json!({
        "printer": view,
        "merged_printer_id": absorbed_bt.id,
    })))
}

fn rebind_live_session_on_link(
    state: &AppState,
    agent_id: &str,
    usb_id: &str,
    bt_id: &str,
    usb_device_key: &str,
    bt_device_key: &str,
    usb_status: &str,
) -> bool {
    let mut sessions = state.agents.sessions.lock().expect("sessions lock");
    let Some(session) = sessions.get_mut(agent_id) else {
        return false;
    };
    session.printer_to_channels.remove(bt_id);
    session.known_printer_channels.remove(bt_id);
    session.channel_to_printer.retain(|_, pid| pid != bt_id);

    let usb_key = ChannelKey::new(TransportKind::Usb, usb_device_key);
    let bt_key = ChannelKey::new(TransportKind::BtClassic, bt_device_key);
    let usb_online = session.devices.get(&usb_key).is_some_and(|d| d.online);
    let bt_present = session.devices.contains_key(&bt_key);
    let bt_online = session.devices.get(&bt_key).is_some_and(|d| d.online);

    if session.devices.contains_key(&usb_key) {
        bind_channel_in_session(session, usb_key, usb_id);
    }
    if bt_present {
        bind_channel_in_session(session, bt_key, usb_id);
    }
    (!usb_online && bt_online) || (usb_online && usb_status != "ready")
}

async fn unlink_channels(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let printer = s
        .store
        .printer(&id)?
        .ok_or_else(|| AppError(axum::http::StatusCode::NOT_FOUND, "设备不存在".into()))?;
    let Some(link) = manual_link_for_printer(&s.store, &id)? else {
        return Err(reject_conflict(
            format!("printer {id} has no manual channel link"),
            "仅支持取消手动关联",
        ));
    };

    let gate = s.device_lock(&printer.config.endpoint).await;
    let Ok(hold) = gate.try_lock_owned() else {
        return Err(reject_conflict(
            format!(
                "device lock held on {} during unlink",
                printer.config.endpoint
            ),
            "设备忙碌，请稍后重试",
        ));
    };
    if s.agents.pinned_channel_for_printer(&id).is_some()
        || s.polling.snapshot_for(&printer).in_flight
    {
        return Err(reject_conflict(
            format!("in-flight print/probe active on {id} during unlink"),
            "设备忙碌，请稍后重试",
        ));
    }

    {
        let c = s.store.lock()?;
        if load_printer(&c, &id)?.is_none() {
            return Err(AppError(
                axum::http::StatusCode::NOT_FOUND,
                "设备不存在".into(),
            ));
        }
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        if existing_manual_link_for_printer_tx(&tx, &id)?.is_none() {
            return Err(reject_conflict(
                format!("manual link disappeared concurrently for {id}"),
                "仅支持取消手动关联",
            ));
        }
        if pending_job_count_tx(&tx, &id)? > 0 {
            return Err(reject_conflict(
                format!("unresolved jobs block unlink on {id}"),
                "设备有进行中的打印任务",
            ));
        }
        delete_link_for_printer_tx(&tx, &id)?;
        reconcile::unlink_channel_identity_tx(
            &tx,
            &id,
            &ChannelKey::new(TransportKind::BtClassic, &link.bt_device_key),
        )?;
        audit(&tx, "printer.channels_unlinked", &id, "已取消手动关联蓝牙")?;
        tx.commit().map_err(anyhow::Error::from)?;
    }

    let (detached_bt, agent_online, usb_online) =
        unbind_live_session_on_unlink(&s, &link.agent_id, &id, &link.bt_device_key);

    drop(hold);

    if agent_online {
        if !usb_online {
            let _ = agent_store::mark_printer_offline_by_endpoint(
                &s.store,
                &printer.config.endpoint,
                "设备未连接",
            );
        } else if printer.config.enabled {
            let used_bt = printer.capabilities["source"]
                .as_str()
                .is_some_and(|src| src.ends_with("_agent_bt"));
            if used_bt || printer.status != "ready" {
                let state_bg = s.clone();
                let printer_bg = printer.clone();
                tokio::spawn(async move {
                    let _ = transport::probe_and_align_width(&state_bg, &printer_bg).await;
                });
            }
        }
    }

    let detached_printer = detached_bt.and_then(|(conn_id, dev)| {
        reconcile::reconcile_unlinked_bt_device(&s, &link.agent_id, conn_id, &dev)
    });

    let latest_usb = s.store.printer(&id)?.unwrap_or(printer);
    let all_printers = s.store.printers()?;
    let next_links = list_all_manual_links(&s.store)?;
    let next_identities = reconcile::list_all_printer_identities(&s.store)?;
    let usb_view = enrich_printer_view_with_context(
        &s,
        &latest_usb,
        crate::supplies::with_look(&latest_usb),
        &all_printers,
        &next_links,
        &next_identities,
    );
    let detached_view = detached_printer.map(|dp| {
        enrich_printer_view_with_context(
            &s,
            &dp,
            crate::supplies::with_look(&dp),
            &all_printers,
            &next_links,
            &next_identities,
        )
    });
    Ok(Json(json!({
        "printer": usb_view,
        "detached_printer": detached_view,
    })))
}

fn unbind_live_session_on_unlink(
    state: &AppState,
    agent_id: &str,
    printer_id: &str,
    bt_device_key: &str,
) -> (Option<(u64, ReportedDevice)>, bool, bool) {
    let mut sessions = state.agents.sessions.lock().expect("sessions lock");
    let Some(session) = sessions.get_mut(agent_id) else {
        return (None, false, false);
    };
    let bt_key = ChannelKey::new(TransportKind::BtClassic, bt_device_key);
    if session.channel_to_printer.get(&bt_key).map(String::as_str) == Some(printer_id) {
        session.channel_to_printer.remove(&bt_key);
    }
    let mut usb_online = false;
    if let Some(list) = session.printer_to_channels.get_mut(printer_id) {
        list.retain(|k| k != &bt_key);
        for other in list.iter() {
            if other.transport == TransportKind::Usb
                && session.devices.get(other).is_some_and(|d| d.online)
            {
                usb_online = true;
            }
        }
        if list.is_empty() {
            session.printer_to_channels.remove(printer_id);
        }
    }
    if let Some(known) = session.known_printer_channels.get_mut(printer_id) {
        known.remove(&bt_key);
        if known.is_empty() {
            session.known_printer_channels.remove(printer_id);
        }
    }
    let reported = session
        .devices
        .get(&bt_key)
        .cloned()
        .map(|dev| (session.conn_id, dev));
    (reported, true, usb_online)
}
