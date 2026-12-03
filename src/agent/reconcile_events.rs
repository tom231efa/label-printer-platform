//! Incremental `agent.device_event` hotplug, detach, and offline transition handling.

use super::{
    bind_or_register_device, identity_store::ReconcileIdentityWriteCap,
    migrate_printer_endpoint_if_idle, should_auto_probe_fbpl, snapshot,
};
use crate::{
    AppState,
    agent::{
        channels::{ChannelKey, is_editor_lite},
        store as agent_store, transport,
    },
};
use lp_agent_proto::{AgentDeviceEvent, AgentEndpoint, DeviceEventKind, TransportKind};

/// Processes an incremental `agent.device_event` hotplug / Bluetooth pairing transition.
pub fn reconcile_device_event(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    ev: AgentDeviceEvent,
) {
    let key = ChannelKey::new(ev.transport, ev.device_key.clone());

    if ev.kind == DeviceEventKind::Detached {
        handle_detached_event(state, agent_id, conn_id, ev.transport, &ev.device_key, &key);
        return;
    }

    let Some(dev) = ev.device else {
        return;
    };
    let mut should_switch = false;
    let mut offline_check: Option<(Option<String>, bool, bool)> = None;
    // One direct adapter holds one printer: a device reported as connected displaces its peers.
    let wifi_connected = dev.transport == TransportKind::WifiDirect
        && dev.online
        && dev.wifi_direct.as_ref().is_some_and(|meta| meta.connected);
    let single_wifi_nic = wifi_connected && state.agents.is_single_wifi_direct_nic(agent_id);
    {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get_mut(agent_id) else {
            return;
        };
        if session.conn_id != conn_id {
            return;
        }
        session.last_seen_at = crate::model::now();
        if ev.kind == DeviceEventKind::Attached && dev.transport == TransportKind::Usb {
            session.editor_lite_attempted.remove(&dev.device_key);
            session.editor_lite_errors.remove(&dev.device_key);
            session.fbpl_probe_attempted.remove(&dev.device_key);
        }
        if dev.online && is_editor_lite(&dev) {
            should_switch = session.editor_lite_attempted.insert(dev.device_key.clone());
        }
        session.put_device(key.clone(), dev.clone());
        if wifi_connected {
            crate::agent::hub::AgentHub::clear_other_wifi_direct_connected_in_session(
                session,
                &dev.device_key,
                dev.adapter_id.as_deref(),
                single_wifi_nic,
            );
        }
        if !dev.online {
            let pid = session.channel_to_printer.get(&key).cloned();
            let has_other_online = pid.as_deref().is_some_and(|p| {
                session.printer_to_channels.get(p).is_some_and(|list| {
                    list.iter()
                        .any(|k| session.devices.get(k).is_some_and(|d| d.online))
                })
            });
            let printing = pid
                .as_deref()
                .is_some_and(|p| state.agents.pinned_channel_for_printer_locked(p).is_some());
            offline_check = Some((pid, has_other_online, printing));
        }
    }

    if should_switch {
        if let Some(token) = state.agents.issue_prereg_token(
            agent_id,
            Some(conn_id),
            TransportKind::Usb,
            &ev.device_key,
            true,
        ) {
            let s = state.clone();
            let aid = agent_id.to_owned();
            tokio::spawn(async move {
                let _ = transport::auto_switch_editor_lite_with_token(&s, &aid, token).await;
            });
        }
        return;
    }

    if let Some((bound_pid, has_other_online, is_printing)) = offline_check {
        handle_offline_update(
            state,
            agent_id,
            dev.transport,
            &dev.device_key,
            bound_pid.as_deref(),
            has_other_online,
            is_printing,
        );
        return;
    }

    if !matches!(
        dev.transport,
        TransportKind::Usb
            | TransportKind::BtClassic
            | TransportKind::WifiDirect
            | TransportKind::Ble
    ) {
        return;
    }

    let mut owned = agent_store::printers_for_agent(&state.store, agent_id).unwrap_or_default();
    if let Some((printer, should_probe)) =
        bind_or_register_device(state, agent_id, conn_id, &dev, &mut owned)
    {
        if should_probe
            && printer.config.enabled
            && state
                .agents
                .pinned_channel_for_printer(&printer.id)
                .is_none()
        {
            let s = state.clone();
            tokio::spawn(async move {
                let _ = transport::probe_and_align_width(&s, &printer).await;
            });
        }
    } else if should_auto_probe_fbpl(state, agent_id, conn_id, &dev)
        && let Some(token) = state.agents.issue_prereg_token(
            agent_id,
            Some(conn_id),
            TransportKind::Usb,
            &dev.device_key,
            false,
        )
    {
        let s = state.clone();
        let aid = agent_id.to_owned();
        let model_hint = dev.model.clone();
        tokio::spawn(async move {
            let _ =
                transport::auto_probe_fbpl_candidate(&s, &aid, token, model_hint.as_deref()).await;
        });
    }
}

fn handle_detached_event(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    transport_kind: TransportKind,
    device_key: &str,
    key: &ChannelKey,
) {
    let (bound_pid, remaining_online, remaining_usb, is_printing) = {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get_mut(agent_id) else {
            return;
        };
        if session.conn_id != conn_id {
            return;
        }
        session.last_seen_at = crate::model::now();
        session.remove_device(key);
        if transport_kind == TransportKind::Usb {
            session.editor_lite_attempted.remove(device_key);
            session.editor_lite_errors.remove(device_key);
            session.fbpl_probe_attempted.remove(device_key);
        }
        let pid = session.channel_to_printer.remove(key);
        let mut has_online = false;
        let mut usb_key = None;
        if let Some(ref pid) = pid
            && let Some(list) = session.printer_to_channels.get_mut(pid)
        {
            list.retain(|k| k != key);
            for other in list.iter() {
                if let Some(d) = session.devices.get(other)
                    && d.online
                {
                    has_online = true;
                }
                if other.transport == TransportKind::Usb && usb_key.is_none() {
                    usb_key = Some(other.device_key.clone());
                }
            }
            if list.is_empty() {
                session.printer_to_channels.remove(pid);
            }
        }
        let printing = pid
            .as_deref()
            .is_some_and(|p| state.agents.pinned_channel_for_printer_locked(p).is_some());
        (pid, has_online, usb_key, printing)
    };

    let printer = bound_pid
        .as_deref()
        .and_then(|pid| state.store.printer(pid).ok().flatten())
        .or_else(|| {
            AgentEndpoint::new(agent_id, transport_kind, device_key)
                .ok()
                .and_then(|ep| {
                    agent_store::find_printer_by_endpoint(&state.store, &ep.to_string())
                        .ok()
                        .flatten()
                })
        });
    let Some(mut printer) = printer else {
        return;
    };

    if is_printing
        || state
            .agents
            .pinned_channel_for_printer(&printer.id)
            .is_some()
    {
        return;
    }

    if remaining_online {
        if matches!(
            transport_kind,
            TransportKind::BtClassic | TransportKind::Ble
        ) && printer
            .config
            .endpoint
            .parse::<AgentEndpoint>()
            .is_ok_and(|ep| matches!(ep.transport, TransportKind::BtClassic | TransportKind::Ble))
            && let Some(usb_key) = remaining_usb
            && let Ok(usb_ep) = AgentEndpoint::new(agent_id, TransportKind::Usb, usb_key)
            && migrate_printer_endpoint_if_idle(&state.store, &printer.id, &usb_ep.to_string())
                .unwrap_or(false)
            && let Ok(Some(updated)) = state.store.printer(&printer.id)
        {
            printer = updated;
        }
        if printer.config.enabled {
            let s = state.clone();
            tokio::spawn(async move {
                let _ = transport::probe_and_align_width(&s, &printer).await;
            });
        }
        return;
    }

    if remaining_usb.is_none()
        && snapshot::maybe_delete_cancelled_printer(
            &state.store,
            &printer.id,
            &ReconcileIdentityWriteCap::mint(),
        )
        .unwrap_or(false)
    {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get_mut(agent_id)
            && session.conn_id == conn_id
        {
            session.known_printer_channels.remove(&printer.id);
        }
    } else if printer.status != "offline" {
        let _ = agent_store::mark_printer_offline_by_endpoint(
            &state.store,
            &printer.config.endpoint,
            "设备已断开",
        );
    }
}

fn handle_offline_update(
    state: &AppState,
    agent_id: &str,
    transport_kind: TransportKind,
    device_key: &str,
    bound_pid: Option<&str>,
    has_other_online: bool,
    is_printing: bool,
) {
    let printer = bound_pid
        .and_then(|pid| state.store.printer(pid).ok().flatten())
        .or_else(|| {
            AgentEndpoint::new(agent_id, transport_kind, device_key)
                .ok()
                .and_then(|ep| {
                    agent_store::find_printer_by_endpoint(&state.store, &ep.to_string())
                        .ok()
                        .flatten()
                })
        });
    let Some(printer) = printer else {
        return;
    };
    if is_printing
        || state
            .agents
            .pinned_channel_for_printer(&printer.id)
            .is_some()
    {
        return;
    }
    if has_other_online {
        if printer.config.enabled {
            let s = state.clone();
            tokio::spawn(async move {
                let _ = transport::probe_and_align_width(&s, &printer).await;
            });
        }
    } else if printer.status != "offline" {
        let _ = agent_store::mark_printer_offline_by_endpoint(
            &state.store,
            &printer.config.endpoint,
            "设备未连接",
        );
    }
}
