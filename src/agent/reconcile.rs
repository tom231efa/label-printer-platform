//! Inventory and hotplug reconciliation for local-agent USB, Bluetooth Classic, BLE, and
//! Wi-Fi Direct devices: auto-registration, multi-channel binding, seamless channel switching,
//! and wireless unpair cleanup.

#[path = "reconcile_identity.rs"]
mod identity_store;
#[path = "reconcile_events.rs"]
mod reconcile_events;
#[path = "reconcile_store.rs"]
mod reconcile_store;
#[path = "reconcile_wifi.rs"]
mod reconcile_wifi;
#[path = "reconcile_snapshot.rs"]
mod snapshot;

pub use identity_store::{PersistedChannelRecord, PrinterIdentityView};
pub(crate) use identity_store::{
    list_all_printer_identities, persisted_channels_for_printer, read_printer_identity,
};
pub use reconcile_events::reconcile_device_event;
pub use reconcile_store::{
    migrate_printer_endpoint_if_idle, restore_wifi_direct_online_if_offline,
};
pub use reconcile_wifi::{reconcile_verified_wifi_direct, reconcile_wifi_direct_scan};
pub(crate) use snapshot::read_agent_reconcile_selection;
pub use snapshot::reconcile_selection_snapshot;

use self::identity_store::ReconcileIdentityWriteCap;
use crate::{
    AppState,
    agent::{
        auto_printer_name, channel_links,
        channels::{
            ChannelKey, bind_channel_in_session, bt_device_matches_stored_usb_printer,
            devices_match_same_printer, extract_usb_device_key_serial, is_editor_lite,
            reported_serial, transport_sort_rank,
        },
        hub::LiveSession,
        is_agent_model_for_transport,
        store::{self as agent_store},
        transport,
    },
    model::{Printer, PrinterInput},
    models,
};
use lp_agent_proto::{
    AgentEndpoint, AgentInventory, IdentificationConfidence, ReportedDevice, TransportKind,
    serial_matches_loose,
};
use std::collections::{HashMap, HashSet};

/// Initializes dedicated SQLite tables for agent printer identities, channels, and reconcile state.
pub(crate) fn initialize_identity_tables(c: &rusqlite::Connection) -> anyhow::Result<()> {
    identity_store::initialize_tables(c)
}

/// Controlled lifecycle hook recording a registered printer's initial channel/serial identity.
pub(crate) fn record_registered_channel_identity(
    store: &crate::store::Store,
    printer_id: &str,
    channel: Option<&ChannelKey>,
    serial: Option<&str>,
) -> anyhow::Result<()> {
    let cap = ReconcileIdentityWriteCap::mint();
    identity_store::record_printer_identity_binding(store, printer_id, channel, serial, &cap)
}

pub(crate) fn record_registered_channel_identity_tx(
    tx: &rusqlite::Connection,
    printer: &Printer,
    channel: Option<&ChannelKey>,
    serial: Option<&str>,
) -> anyhow::Result<()> {
    let cap = ReconcileIdentityWriteCap::mint();
    identity_store::record_printer_identity_binding_for_printer_tx(
        tx, printer, channel, serial, &cap,
    )
}

/// Controlled lifecycle hook merging identity tables during transactional manual BT-to-USB link.
pub(crate) fn merge_linked_printer_identity_tx(
    tx: &rusqlite::Connection,
    kept_usb: &Printer,
    absorbed_bt: &Printer,
    bt_device_key: &str,
) -> anyhow::Result<()> {
    let cap = ReconcileIdentityWriteCap::mint();
    identity_store::merge_printer_identities_tx(tx, kept_usb, absorbed_bt, bt_device_key, &cap)
}

/// Controlled lifecycle hook removing a manually unlinked channel from `agent_printer_channels`.
pub(crate) fn unlink_channel_identity_tx(
    tx: &rusqlite::Connection,
    printer_id: &str,
    channel: &ChannelKey,
) -> anyhow::Result<()> {
    let cap = ReconcileIdentityWriteCap::mint();
    identity_store::remove_channel_from_identity_tx(tx, printer_id, channel, &cap)
}

/// Controlled lifecycle hook removing identity rows when a printer is deleted or identity-edited.
pub(crate) fn delete_printer_identity_tx(
    tx: &rusqlite::Connection,
    printer_id: &str,
) -> anyhow::Result<()> {
    let cap = ReconcileIdentityWriteCap::mint();
    identity_store::delete_printer_identity_tx(tx, printer_id, &cap)
}

/// Controlled lifecycle hook removing all identity & reconcile rows when an agent is uninstalled.
pub(crate) fn delete_agent_identities_tx(
    tx: &rusqlite::Connection,
    agent_id: &str,
) -> anyhow::Result<()> {
    let cap = ReconcileIdentityWriteCap::mint();
    identity_store::delete_agent_identities_tx(tx, agent_id, &cap)
}

pub(super) fn find_peer_printer_in_session(
    session: &LiveSession,
    agent_id: &str,
    dev: &ReportedDevice,
    owned: &[Printer],
    owned_ids: &HashSet<String>,
) -> Option<String> {
    let mut matched: Option<String> = None;
    for (other_key, other_dev) in &session.devices {
        if other_key.transport == dev.transport || !devices_match_same_printer(other_dev, dev) {
            continue;
        }
        let pid = session
            .channel_to_printer
            .get(other_key)
            .cloned()
            .or_else(|| {
                AgentEndpoint::new(agent_id, other_key.transport, &other_key.device_key)
                    .ok()
                    .and_then(|ep| {
                        let ep_str = ep.to_string();
                        owned
                            .iter()
                            .find(|p| p.config.endpoint == ep_str)
                            .map(|p| p.id.clone())
                    })
            });
        let Some(pid) = pid else {
            continue;
        };
        if !owned_ids.contains(&pid) {
            continue;
        }
        let conflict = session.printer_to_channels.get(&pid).is_some_and(|list| {
            list.iter()
                .any(|k| k.transport == dev.transport && k.device_key != dev.device_key)
        });
        if conflict {
            continue;
        }
        if let Some(ref existing) = matched {
            if existing != &pid {
                return None;
            }
        } else {
            matched = Some(pid);
        }
    }
    matched
}

pub(super) fn find_stored_usb_peer_printer(
    agent_id: &str,
    dev: &ReportedDevice,
    owned: &[Printer],
    session_channels: &HashMap<String, Vec<ChannelKey>>,
) -> Option<Printer> {
    let mut matched: Option<Printer> = None;
    for p in owned {
        if !bt_device_matches_stored_usb_printer(agent_id, p, dev) {
            continue;
        }
        let conflict = session_channels.get(&p.id).is_some_and(|list| {
            list.iter()
                .any(|k| k.transport == dev.transport && k.device_key != dev.device_key)
        });
        if conflict {
            continue;
        }
        if matched.is_some() {
            return None;
        }
        matched = Some(p.clone());
    }
    matched
}

/// Processes a full `agent.inventory` snapshot for USB and Bluetooth Classic devices.
///
/// Selection state and explicit cancellations are reconciled exclusively via
/// [`reconcile_selection_snapshot`] (`agent.selection_snapshot`); inventory only updates live
/// hardware presence, bindings, probes, and deferred deletion checks.
pub fn reconcile_inventory(state: &AppState, agent_id: &str, conn_id: u64, inv: AgentInventory) {
    let mut to_switch = Vec::new();
    let mut reported_sorted = Vec::with_capacity(inv.devices.len());
    let mut present_keys = HashSet::new();

    {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get_mut(agent_id) else {
            return;
        };
        if session.conn_id != conn_id {
            return;
        }
        session.last_seen_at = crate::model::now();
        session.clear_devices();
        session.channel_to_printer.clear();
        session.printer_to_channels.clear();
        let mut online_usb_keys = HashSet::new();

        for dev in inv.devices {
            let key = ChannelKey::from_reported(&dev);
            present_keys.insert(key.clone());
            if dev.online && dev.transport == TransportKind::Usb {
                online_usb_keys.insert(dev.device_key.clone());
                if is_editor_lite(&dev)
                    && session.editor_lite_attempted.insert(dev.device_key.clone())
                {
                    to_switch.push(dev.device_key.clone());
                }
            }
            reported_sorted.push(dev.clone());
            session.put_device(key, dev);
        }
        session
            .editor_lite_errors
            .retain(|k, _| online_usb_keys.contains(k));
        session
            .fbpl_probe_attempted
            .retain(|k| online_usb_keys.contains(k));
    }
    state
        .agents
        .backfill_concurrency_from_inventory(agent_id, conn_id, &reported_sorted);

    reported_sorted.sort_by(|a, b| {
        transport_sort_rank(a.transport)
            .cmp(&transport_sort_rank(b.transport))
            .then_with(|| a.device_key.cmp(&b.device_key))
    });

    let mut owned = agent_store::printers_for_agent(&state.store, agent_id).unwrap_or_default();
    let mut probes_by_id: HashMap<String, Printer> = HashMap::new();
    let mut to_probe_fbpl: Vec<(String, Option<String>)> = Vec::new();

    for dev in &reported_sorted {
        if !matches!(
            dev.transport,
            TransportKind::Usb
                | TransportKind::BtClassic
                | TransportKind::WifiDirect
                | TransportKind::Ble
        ) || is_editor_lite(dev)
        {
            continue;
        }
        if let Some((printer, should_probe)) =
            bind_or_register_device(state, agent_id, conn_id, dev, &mut owned)
        {
            if should_probe && printer.config.enabled {
                probes_by_id.entry(printer.id.clone()).or_insert(printer);
            }
        } else if should_auto_probe_fbpl(state, agent_id, conn_id, dev) {
            to_probe_fbpl.push((dev.device_key.clone(), dev.model.clone()));
        }
    }

    let (online_printer_ids, printing_ids, bound_usb_by_pid) = {
        let sessions = state.agents.sessions.lock().expect("sessions lock");
        let printing_ids = state.agents.active_printer_ids_locked();
        let mut online_ids = HashSet::new();
        let mut usb_by_pid: HashMap<String, String> = HashMap::new();
        if let Some(session) = sessions.get(agent_id)
            && session.conn_id == conn_id
        {
            for (pid, keys) in &session.printer_to_channels {
                for key in keys {
                    if let Some(dev) = session.devices.get(key) {
                        if dev.online {
                            online_ids.insert(pid.clone());
                        }
                        if key.transport == TransportKind::Usb {
                            usb_by_pid
                                .entry(pid.clone())
                                .or_insert_with(|| key.device_key.clone());
                        }
                    }
                }
            }
        }
        (online_ids, printing_ids, usb_by_pid)
    };

    let mut deleted_printer_ids = Vec::new();
    for p in owned {
        if printing_ids.contains(&p.id) {
            probes_by_id.remove(&p.id);
            continue;
        }
        let Ok(ep) = p.config.endpoint.parse::<AgentEndpoint>() else {
            continue;
        };
        let primary_key = ChannelKey::from_endpoint(&ep);
        if online_printer_ids.contains(&p.id) {
            if matches!(ep.transport, TransportKind::BtClassic | TransportKind::Ble)
                && !present_keys.contains(&primary_key)
                && let Some(usb_key) = bound_usb_by_pid.get(&p.id)
                && let Ok(usb_ep) = AgentEndpoint::new(agent_id, TransportKind::Usb, usb_key)
                && migrate_printer_endpoint_if_idle(&state.store, &p.id, &usb_ep.to_string())
                    .unwrap_or(false)
                && let Ok(Some(updated)) = state.store.printer(&p.id)
            {
                probes_by_id.insert(updated.id.clone(), updated);
            }
            continue;
        }

        probes_by_id.remove(&p.id);

        if !bound_usb_by_pid.contains_key(&p.id)
            && snapshot::maybe_delete_cancelled_printer(
                &state.store,
                &p.id,
                &ReconcileIdentityWriteCap::mint(),
            )
            .unwrap_or(false)
        {
            deleted_printer_ids.push(p.id.clone());
            continue;
        }

        if p.status != "offline" {
            let _ = agent_store::mark_printer_offline_by_endpoint(
                &state.store,
                &p.config.endpoint,
                "设备未连接",
            );
        }
    }
    if !deleted_printer_ids.is_empty() {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get_mut(agent_id)
            && session.conn_id == conn_id
        {
            for pid in deleted_printer_ids {
                session.known_printer_channels.remove(&pid);
            }
        }
    }

    for device_key in to_switch {
        if let Some(token) = state.agents.issue_prereg_token(
            agent_id,
            Some(conn_id),
            TransportKind::Usb,
            &device_key,
            true,
        ) {
            let s = state.clone();
            let aid = agent_id.to_owned();
            tokio::spawn(async move {
                let _ = transport::auto_switch_editor_lite_with_token(&s, &aid, token).await;
            });
        }
    }

    for (device_key, model_hint) in to_probe_fbpl {
        if let Some(token) = state.agents.issue_prereg_token(
            agent_id,
            Some(conn_id),
            TransportKind::Usb,
            &device_key,
            false,
        ) {
            let s = state.clone();
            let aid = agent_id.to_owned();
            tokio::spawn(async move {
                let _ =
                    transport::auto_probe_fbpl_candidate(&s, &aid, token, model_hint.as_deref())
                        .await;
            });
        }
    }

    for printer in probes_by_id.into_values() {
        let s = state.clone();
        tokio::spawn(async move {
            let _ = transport::probe_and_align_width(&s, &printer).await;
        });
    }
}

/// Immediately re-evaluates deferred deletion when a printer's job enters a terminal state inside
/// `store::save_job`, so a printer whose entire persisted channel set was explicitly cancelled is
/// removed as soon as its last unresolved job finishes without waiting for another inventory.
pub(crate) fn maybe_delete_cancelled_printer_after_job_terminal_tx(
    tx: &rusqlite::Connection,
    printer_id: &str,
) -> anyhow::Result<bool> {
    let cap = ReconcileIdentityWriteCap::mint();
    snapshot::maybe_delete_cancelled_printer_tx(tx, printer_id, &cap)
}

/// Extracts the known hardware serial for a registered agent printer (preferring the dedicated
/// `agent_printer_identities.serial` column, falling back to a USB `sn-` device key).
pub(crate) fn known_printer_serial(
    printer: &Printer,
    identity: Option<&PrinterIdentityView>,
) -> Option<String> {
    if let Some(sn) = identity
        .and_then(|id| id.serial.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(sn.to_owned());
    }
    printer
        .config
        .endpoint
        .parse::<AgentEndpoint>()
        .ok()
        .filter(|ep| ep.transport == TransportKind::Usb)
        .and_then(|ep| extract_usb_device_key_serial(&ep.device_key).map(str::to_owned))
}

/// Returns `true` when `dev` conflicts with the registered identity of `printer` (different
/// adapter, different model, or different hardware serial).
pub(crate) fn reported_device_conflicts_with_printer(
    printer: &Printer,
    identity: Option<&PrinterIdentityView>,
    dev: &ReportedDevice,
) -> bool {
    if let Some(adapter) = dev
        .adapter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && adapter != printer.config.adapter
    {
        return true;
    }
    if let Some(model) = dev
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && model != printer.config.model
    {
        return true;
    }
    if let (Some(expected_sn), Some(incoming_sn)) = (
        known_printer_serial(printer, identity),
        reported_serial(dev),
    ) && !serial_matches_loose(&expected_sn, incoming_sn)
    {
        return true;
    }
    false
}

fn persist_and_refresh_owned(
    state: &AppState,
    owned: &mut Vec<Printer>,
    printer: Printer,
    key: &ChannelKey,
    dev: &ReportedDevice,
) -> Printer {
    let cap = ReconcileIdentityWriteCap::mint();
    let _ = identity_store::record_printer_identity_binding(
        &state.store,
        &printer.id,
        Some(key),
        reported_serial(dev),
        &cap,
    );
    if !owned.iter().any(|p| p.id == printer.id) {
        owned.push(printer.clone());
    }
    printer
}

pub(super) fn bind_or_register_device(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    dev: &ReportedDevice,
    owned: &mut Vec<Printer>,
) -> Option<(Printer, bool)> {
    let endpoint = AgentEndpoint::new(agent_id, dev.transport, &dev.device_key).ok()?;
    let endpoint_str = endpoint.to_string();
    let key = ChannelKey::from_reported(dev);
    let owned_ids: HashSet<String> = owned.iter().map(|p| p.id.clone()).collect();
    let identities = identity_store::list_all_printer_identities(&state.store).unwrap_or_default();

    if let Some(existing) = owned
        .iter()
        .find(|p| p.config.endpoint == endpoint_str)
        .cloned()
    {
        if !crate::agent::channels::verify_reported_device_matches_printer(
            &existing,
            identities.get(&existing.id),
            &key,
            dev,
        ) {
            let _ = agent_store::mark_printer_offline_by_endpoint(
                &state.store,
                &existing.config.endpoint,
                "设备身份不匹配",
            );
            return None;
        }
        let existing = persist_and_refresh_owned(state, owned, existing, &key, dev);
        let should_probe =
            bind_and_decide_probe(state, agent_id, conn_id, &existing, key, dev.online);
        return Some((existing, should_probe));
    }

    // Persisted manual BT-to-USB channel link takes precedence over persisted/serial matching.
    if dev.transport == TransportKind::BtClassic
        && let Ok(Some(linked_pid)) =
            channel_links::find_printer_id_for_manual_bt(&state.store, agent_id, &dev.device_key)
        && let Some(existing) = owned.iter().find(|p| p.id == linked_pid).cloned()
    {
        if !crate::agent::channels::verify_reported_device_matches_printer(
            &existing,
            identities.get(&existing.id),
            &key,
            dev,
        ) {
            return None;
        }
        let existing = persist_and_refresh_owned(state, owned, existing, &key, dev);
        let should_probe =
            bind_and_decide_probe(state, agent_id, conn_id, &existing, key, dev.online);
        return Some((existing, should_probe));
    }

    // Persisted auto-merged channel association survives reconnect even when peer channel is absent.
    if let Some(existing) = owned
        .iter()
        .find(|p| identity_store::printer_has_persisted_channel(p, &key, identities.get(&p.id)))
        .cloned()
        && (dev.transport != TransportKind::BtClassic
            || !channel_links::manual_link_for_printer(&state.store, &existing.id)
                .ok()
                .flatten()
                .is_some_and(|l| l.bt_device_key != dev.device_key))
    {
        if !crate::agent::channels::verify_reported_device_matches_printer(
            &existing,
            identities.get(&existing.id),
            &key,
            dev,
        ) {
            return None;
        }
        let existing = persist_and_refresh_owned(state, owned, existing, &key, dev);
        let should_probe =
            bind_and_decide_probe(state, agent_id, conn_id, &existing, key, dev.online);
        return Some((existing, should_probe));
    }

    let peer_printer = {
        let sessions = state.agents.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get(agent_id)
            && session.conn_id == conn_id
        {
            find_peer_printer_in_session(session, agent_id, dev, owned, &owned_ids)
                .and_then(|pid| owned.iter().find(|p| p.id == pid).cloned())
                .or_else(|| {
                    find_stored_usb_peer_printer(agent_id, dev, owned, &session.printer_to_channels)
                })
        } else {
            None
        }
    };
    if let Some(existing) = peer_printer
        && !reported_device_conflicts_with_printer(&existing, identities.get(&existing.id), dev)
        && (dev.transport != TransportKind::BtClassic
            || !channel_links::manual_link_for_printer(&state.store, &existing.id)
                .ok()
                .flatten()
                .is_some_and(|l| l.bt_device_key != dev.device_key))
    {
        let existing = persist_and_refresh_owned(state, owned, existing, &key, dev);
        let should_probe =
            bind_and_decide_probe(state, agent_id, conn_id, &existing, key, dev.online);
        return Some((existing, should_probe));
    }

    if !dev.online || dev.identification_confidence != IdentificationConfidence::Confirmed {
        return None;
    }
    let (adapter, model_name) = (dev.adapter.as_deref()?, dev.model.as_deref()?);
    let model = models::find(adapter, model_name)
        .filter(|m| is_agent_model_for_transport(m, dev.transport))?;

    let input = PrinterInput {
        name: auto_printer_name(model.name, &dev.device_key),
        manufacturer: model.manufacturer.to_owned(),
        model: model.name.to_owned(),
        location: String::new(),
        adapter: model.adapter.to_owned(),
        endpoint: endpoint_str,
        web_url: None,
        media_width_mm: transport::default_media_width(model),
        enabled: true,
    };
    if state.config.printer(&input).is_err() {
        return None;
    }
    let (printer, _created) = agent_store::auto_register_printer(&state.store, input).ok()?;
    let printer = persist_and_refresh_owned(state, owned, printer, &key, dev);
    let should_probe = bind_and_decide_probe(state, agent_id, conn_id, &printer, key, true);
    Some((printer, should_probe))
}

/// Runs the existing auto-registration and probe flow for a Bluetooth Classic device whose
/// manual link was just removed while the agent session is online.
pub(crate) fn reconcile_unlinked_bt_device(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    dev: &ReportedDevice,
) -> Option<Printer> {
    if dev.transport != TransportKind::BtClassic {
        return None;
    }
    let mut owned = agent_store::printers_for_agent(&state.store, agent_id).unwrap_or_default();
    let (printer, should_probe) =
        bind_or_register_device(state, agent_id, conn_id, dev, &mut owned)?;
    if should_probe && printer.config.enabled {
        let s = state.clone();
        let p = printer.clone();
        tokio::spawn(async move {
            let _ = transport::probe_and_align_width(&s, &p).await;
        });
    }
    Some(printer)
}

pub(super) fn should_auto_probe_fbpl(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    dev: &ReportedDevice,
) -> bool {
    if !dev.online
        || dev.transport != TransportKind::Usb
        || is_editor_lite(dev)
        || dev.identification_confidence == IdentificationConfidence::Confirmed
        || dev.adapter.as_deref() != Some(models::ADAPTER_BROTHER_FBPL)
    {
        return false;
    }
    let mut sessions = state.agents.sessions.lock().expect("sessions lock");
    let Some(session) = sessions.get_mut(agent_id) else {
        return false;
    };
    if session.conn_id != conn_id {
        return false;
    }
    let key = ChannelKey::from_reported(dev);
    if session.channel_to_printer.contains_key(&key) {
        return false;
    }
    session.fbpl_probe_attempted.insert(dev.device_key.clone())
}

pub(super) fn bind_and_decide_probe(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    printer: &Printer,
    key: ChannelKey,
    dev_online: bool,
) -> bool {
    let (should_probe, restore_wd_online) = {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get_mut(agent_id) else {
            return false;
        };
        if session.conn_id != conn_id {
            return false;
        }
        bind_channel_in_session(session, key.clone(), &printer.id);
        if !dev_online
            || state
                .agents
                .pinned_channel_for_printer_locked(&printer.id)
                .is_some()
        {
            return false;
        }
        let has_online = |tr: TransportKind| {
            session
                .printer_to_channels
                .get(&printer.id)
                .is_some_and(|list| {
                    list.iter().any(|k| {
                        k.transport == tr && session.devices.get(k).is_some_and(|d| d.online)
                    })
                })
        };
        let usb_online = has_online(TransportKind::Usb);
        let bt_online = has_online(TransportKind::BtClassic);
        let wd_online = has_online(TransportKind::WifiDirect);
        let wd_connected = session
            .devices
            .get(&key)
            .and_then(|d| d.wifi_direct.as_ref())
            .is_some_and(|wd| wd.connected);
        match key.transport {
            TransportKind::Usb => (true, false),
            TransportKind::BtClassic => (!usb_online || printer.status != "ready", false),
            TransportKind::WifiDirect => {
                let active = !usb_online && !bt_online;
                if wd_connected {
                    (active && printer.status != "ready", false)
                } else {
                    // Never force a Wi-Fi switch during inventory/event reconciliation; recover
                    // cached online status when the AP returns into scan range.
                    (false, active && printer.status == "offline")
                }
            }
            TransportKind::Ble => (
                (!usb_online && !bt_online && !wd_online) || printer.status != "ready",
                false,
            ),
        }
    };
    if restore_wd_online {
        let _ = restore_wifi_direct_online_if_offline(&state.store, &printer.id);
    }
    should_probe
}
