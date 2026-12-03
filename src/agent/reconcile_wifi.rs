//! Wi-Fi Direct reconciliation helpers: on-demand scan reconciliation and post-verification
//! registration / serial-based auto-merge without touching USB, Bluetooth Classic, or BLE entries.

use super::{
    bind_and_decide_probe, bind_or_register_device, find_peer_printer_in_session,
    find_stored_usb_peer_printer, restore_wifi_direct_online_if_offline,
};
use crate::{
    AppState,
    agent::{
        auto_printer_name,
        channels::{ChannelKey, bind_channel_in_session},
        hub::AgentHub,
        is_agent_model_for_transport, store as agent_store, transport,
    },
    model::{Printer, PrinterInput},
    models,
};
use lp_agent_proto::{AgentEndpoint, IdentificationConfidence, ReportedDevice, TransportKind};
use std::collections::{HashMap, HashSet};

/// Reconciles Wi-Fi Direct devices returned by an on-demand `wifi.scan` RPC.
///
/// Updates only `TransportKind::WifiDirect` entries in the live session (preserving USB, BT
/// Classic, and BLE bindings), marks vanished Wi-Fi-Direct-only printers `offline` without
/// deleting them, and auto-registers or serial-merges `Confirmed` devices.
pub fn reconcile_wifi_direct_scan(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    devices: &[ReportedDevice],
) {
    let wd_devices: Vec<ReportedDevice> = devices
        .iter()
        .filter(|d| d.transport == TransportKind::WifiDirect)
        .cloned()
        .collect();
    let mut present_wd_keys = HashSet::with_capacity(wd_devices.len());

    {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get_mut(agent_id) else {
            return;
        };
        if session.conn_id != conn_id {
            return;
        }
        session.last_seen_at = crate::model::now();

        let stale_keys: Vec<ChannelKey> = session
            .devices
            .keys()
            .filter(|k| k.transport == TransportKind::WifiDirect)
            .cloned()
            .collect();
        for key in stale_keys {
            session.remove_device(&key);
            if let Some(pid) = session.channel_to_printer.remove(&key)
                && let Some(list) = session.printer_to_channels.get_mut(&pid)
            {
                list.retain(|k| k != &key);
                if list.is_empty() {
                    session.printer_to_channels.remove(&pid);
                }
            }
        }
        for dev in &wd_devices {
            let key = ChannelKey::from_reported(dev);
            present_wd_keys.insert(key.clone());
            session.put_device(key, dev.clone());
        }
    }

    let mut owned = agent_store::printers_for_agent(&state.store, agent_id).unwrap_or_default();
    let mut probes_by_id: HashMap<String, Printer> = HashMap::new();
    for dev in &wd_devices {
        if let Some((printer, should_probe)) =
            bind_or_register_device(state, agent_id, conn_id, dev, &mut owned)
            && should_probe
            && printer.config.enabled
        {
            probes_by_id.entry(printer.id.clone()).or_insert(printer);
        }
    }

    let (online_printer_ids, printing_ids) = {
        let sessions = state.agents.sessions.lock().expect("sessions lock");
        let printing_ids = state.agents.active_printer_ids_locked();
        let mut online_ids = HashSet::new();
        if let Some(session) = sessions.get(agent_id)
            && session.conn_id == conn_id
        {
            for (pid, keys) in &session.printer_to_channels {
                if keys
                    .iter()
                    .any(|k| session.devices.get(k).is_some_and(|d| d.online))
                {
                    online_ids.insert(pid.clone());
                }
            }
        }
        (online_ids, printing_ids)
    };

    for p in owned {
        if printing_ids.contains(&p.id) || online_printer_ids.contains(&p.id) {
            continue;
        }
        let Ok(ep) = p.config.endpoint.parse::<AgentEndpoint>() else {
            continue;
        };
        if ep.transport == TransportKind::WifiDirect
            && !present_wd_keys.contains(&ChannelKey::from_endpoint(&ep))
            && p.status != "offline"
        {
            let _ = agent_store::mark_printer_offline_by_endpoint(
                &state.store,
                &p.config.endpoint,
                "设备未连接",
            );
        }
    }

    for printer in probes_by_id.into_values() {
        let s = state.clone();
        tokio::spawn(async move {
            let _ = transport::probe_and_align_width(&s, &printer).await;
        });
    }
}

fn merge_with_existing_reported(dev: &mut ReportedDevice, prev: &ReportedDevice) {
    let has_adapter_id = dev
        .adapter_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if !has_adapter_id
        && let Some(prev_aid) = prev
            .adapter_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        dev.adapter_id = Some(prev_aid.to_owned());
    }
    let has_serial = dev.serial.as_deref().is_some_and(|s| !s.trim().is_empty());
    if !has_serial
        && let Some(prev_sn) = prev
            .serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        dev.serial = Some(prev_sn.to_owned());
    }
    if dev.protocol_family.is_none() {
        dev.protocol_family = prev.protocol_family.clone();
    }
    if let (Some(cur_meta), Some(prev_meta)) = (dev.wifi_direct.as_mut(), prev.wifi_direct.as_ref())
    {
        if cur_meta.bssid.is_none() {
            cur_meta.bssid = prev_meta.bssid.clone();
        }
        if cur_meta.signal_percent.is_none() {
            cur_meta.signal_percent = prev_meta.signal_percent;
        }
        cur_meta.custom_ssid = cur_meta.custom_ssid || prev_meta.custom_ssid;
    }
}

/// Inserts a freshly verified `Confirmed` Wi-Fi Direct device into the live session and binds,
/// auto-merges (by full hardware serial), or registers it as a printer.
///
/// Returns `Some((printer, created_new))` when a printer is bound or created.
pub fn reconcile_verified_wifi_direct(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    mut dev: ReportedDevice,
) -> Option<(Printer, bool)> {
    if dev.transport != TransportKind::WifiDirect
        || !dev.online
        || dev.identification_confidence != IdentificationConfidence::Confirmed
    {
        return None;
    }
    let key = ChannelKey::from_reported(&dev);
    let single_nic = state.agents.is_single_wifi_direct_nic(agent_id);
    {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        let session = sessions.get_mut(agent_id)?;
        if session.conn_id != conn_id {
            return None;
        }
        session.last_seen_at = crate::model::now();
        if let Some(prev) = session.devices.get(&key) {
            merge_with_existing_reported(&mut dev, prev);
        }
        session.put_device(key.clone(), dev.clone());
        if dev.online && dev.wifi_direct.as_ref().is_some_and(|m| m.connected) {
            AgentHub::clear_other_wifi_direct_connected_in_session(
                session,
                &dev.device_key,
                dev.adapter_id.as_deref(),
                single_nic,
            );
        }
    }

    let endpoint = AgentEndpoint::new(agent_id, TransportKind::WifiDirect, &dev.device_key).ok()?;
    let endpoint_str = endpoint.to_string();
    let owned = agent_store::printers_for_agent(&state.store, agent_id).unwrap_or_default();
    let owned_ids: HashSet<String> = owned.iter().map(|p| p.id.clone()).collect();
    let identities =
        super::identity_store::list_all_printer_identities(&state.store).unwrap_or_default();
    let cap = super::identity_store::ReconcileIdentityWriteCap::mint();

    if let Some(existing) = owned
        .iter()
        .find(|p| p.config.endpoint == endpoint_str)
        .cloned()
    {
        if !crate::agent::channels::verify_reported_device_matches_printer(
            &existing,
            identities.get(&existing.id),
            &key,
            &dev,
        ) {
            let _ = agent_store::mark_printer_offline_by_endpoint(
                &state.store,
                &existing.config.endpoint,
                "设备身份不匹配",
            );
            return None;
        }
        let _ = super::identity_store::record_printer_identity_binding(
            &state.store,
            &existing.id,
            Some(&key),
            crate::agent::channels::reported_serial(&dev),
            &cap,
        );
        let _ = bind_and_decide_probe(state, agent_id, conn_id, &existing, key, true);
        if existing.status == "offline" {
            let _ = restore_wifi_direct_online_if_offline(&state.store, &existing.id);
        }
        return Some((existing, false));
    }

    if let Some(existing) = owned
        .iter()
        .find(|p| {
            super::identity_store::printer_has_persisted_channel(p, &key, identities.get(&p.id))
        })
        .cloned()
    {
        if !crate::agent::channels::verify_reported_device_matches_printer(
            &existing,
            identities.get(&existing.id),
            &key,
            &dev,
        ) {
            return None;
        }
        let _ = super::identity_store::record_printer_identity_binding(
            &state.store,
            &existing.id,
            Some(&key),
            crate::agent::channels::reported_serial(&dev),
            &cap,
        );
        let _ = bind_and_decide_probe(state, agent_id, conn_id, &existing, key, true);
        if existing.status == "offline" {
            let _ = restore_wifi_direct_online_if_offline(&state.store, &existing.id);
        }
        return Some((existing, false));
    }

    let peer_printer = {
        let sessions = state.agents.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get(agent_id)
            && session.conn_id == conn_id
        {
            find_peer_printer_in_session(session, agent_id, &dev, &owned, &owned_ids)
                .and_then(|pid| owned.iter().find(|p| p.id == pid).cloned())
                .or_else(|| {
                    find_stored_usb_peer_printer(
                        agent_id,
                        &dev,
                        &owned,
                        &session.printer_to_channels,
                    )
                })
        } else {
            None
        }
    };
    if let Some(existing) = peer_printer
        && !super::reported_device_conflicts_with_printer(
            &existing,
            identities.get(&existing.id),
            &dev,
        )
    {
        let _ = super::identity_store::record_printer_identity_binding(
            &state.store,
            &existing.id,
            Some(&key),
            crate::agent::channels::reported_serial(&dev),
            &cap,
        );
        let _ = bind_and_decide_probe(state, agent_id, conn_id, &existing, key, true);
        if existing.status == "offline" {
            let _ = restore_wifi_direct_online_if_offline(&state.store, &existing.id);
        }
        return Some((existing, false));
    }

    let (adapter, model_name) = (dev.adapter.as_deref()?, dev.model.as_deref()?);
    let model = models::find(adapter, model_name)
        .filter(|m| is_agent_model_for_transport(m, TransportKind::WifiDirect))?;
    let name = auto_printer_name(model.name, &dev.device_key);
    let input = PrinterInput {
        name,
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
    let (printer, created) = agent_store::auto_register_printer(&state.store, input).ok()?;
    let _ = agent_store::record_printer_agent_serial(
        &state.store,
        &printer.id,
        crate::agent::channels::reported_serial(&dev),
    );
    let printer = state
        .store
        .printer(&printer.id)
        .ok()
        .flatten()
        .unwrap_or(printer);
    {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get_mut(agent_id)
            && session.conn_id == conn_id
        {
            bind_channel_in_session(session, key, &printer.id);
        }
    }
    Some((printer, created))
}
