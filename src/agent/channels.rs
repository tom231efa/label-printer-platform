//! Multi-transport channel identity, dual-channel (USB + Bluetooth Classic) same-device matching,
//! automatic USB-preferred channel selection, and printer API view enrichment.

#[path = "channels_anchor.rs"]
mod anchor;

pub(crate) use anchor::{extract_usb_device_key_vid_pid, verify_reported_device_matches_printer};

use crate::{
    AppState,
    agent::{
        channel_links::{self, ManualChannelLink},
        hub::{AgentHub, LiveSession},
        is_agent_model_for_transport,
        reconcile::{self, PrinterIdentityView},
        transport::parse_agent_endpoint,
    },
    model::Printer,
    models,
};
use anyhow::Result;
use lp_agent_proto::{
    AgentEndpoint, IdentificationConfidence, ReportedDevice, TransportKind, serial_matches_loose,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Composite key isolating per-transport device identities inside one agent session.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelKey {
    pub transport: TransportKind,
    pub device_key: String,
}

impl ChannelKey {
    pub fn new(transport: TransportKind, device_key: impl Into<String>) -> Self {
        Self {
            transport,
            device_key: device_key.into(),
        }
    }

    pub fn from_reported(dev: &ReportedDevice) -> Self {
        Self::new(dev.transport, dev.device_key.clone())
    }

    pub fn from_endpoint(ep: &AgentEndpoint) -> Self {
        Self::new(ep.transport, ep.device_key.clone())
    }

    /// Returns the canonicalized key matching the agent's local `canonical_selection_key` rule
    /// (case-sensitive for USB, ASCII-lowercase for wireless transports).
    pub fn canonical(&self) -> Self {
        let trimmed = self.device_key.trim();
        let key = match self.transport {
            TransportKind::Usb => trimmed.to_owned(),
            TransportKind::BtClassic | TransportKind::Ble | TransportKind::WifiDirect => {
                trimmed.to_ascii_lowercase()
            }
        };
        Self {
            transport: self.transport,
            device_key: key,
        }
    }
}

/// Unforgeable verified agent transport channel selected for one probe, print job, or maintenance
/// operation.
///
/// The private `printer_id`, `conn_id`, and `identity_version` fields guarantee that external
/// modules cannot fabricate a `ResolvedChannel` directly; it can ONLY be issued by
/// [`verify_channel_belongs_to_printer_now`] (via [`resolve_channel_with_link`]) after confirming
/// positive identity match against the transport's authoritative anchor, and re-verified inside
/// the send lock right before any frame leaves the platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedChannel {
    pub agent_id: String,
    pub transport: TransportKind,
    pub device_key: String,
    pub adapter_id: Option<String>,
    printer_id: String,
    conn_id: u64,
    identity_version: u64,
}

impl ResolvedChannel {
    pub(crate) fn printer_id(&self) -> &str {
        &self.printer_id
    }

    pub(crate) fn conn_id(&self) -> u64 {
        self.conn_id
    }

    pub(crate) fn identity_version(&self) -> u64 {
        self.identity_version
    }
}

/// Public per-channel status attached to agent printer JSON responses for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrinterChannelView {
    pub transport: TransportKind,
    pub device_key: String,
    pub online: bool,
    pub active: bool,
}

pub(crate) fn transport_sort_rank(transport: TransportKind) -> u8 {
    match transport {
        TransportKind::Usb => 0,
        TransportKind::BtClassic => 1,
        TransportKind::WifiDirect => 2,
        TransportKind::Ble => 3,
    }
}

pub(crate) fn is_editor_lite(dev: &ReportedDevice) -> bool {
    dev.transport == TransportKind::Usb
        && (dev.editor_lite
            || dev.identification_confidence == IdentificationConfidence::EditorLite)
}

/// Extracts the sanitized serial component from a standard USB `device_key`
/// (`{vid:04x}-{pid:04x}-sn-{serial}` produced by `lp_agent_proto::build_usb_device_key`).
/// Returns `None` for path-based USB keys or non-USB keys.
pub fn extract_usb_device_key_serial(device_key: &str) -> Option<&str> {
    let bytes = device_key.as_bytes();
    if bytes.len() <= 13
        || bytes[4] != b'-'
        || bytes[9] != b'-'
        || &device_key[10..13] != "sn-"
        || !bytes[..4].iter().all(u8::is_ascii_hexdigit)
        || !bytes[5..9].iter().all(u8::is_ascii_hexdigit)
    {
        return None;
    }
    let serial = device_key[13..].trim();
    (!serial.is_empty()).then_some(serial)
}

pub(crate) fn is_dual_usb_bt_model(adapter: &str, model_name: &str) -> bool {
    is_dual_transport_model(
        adapter,
        model_name,
        TransportKind::Usb,
        TransportKind::BtClassic,
    )
}

pub(crate) fn is_dual_transport_model(
    adapter: &str,
    model_name: &str,
    a: TransportKind,
    b: TransportKind,
) -> bool {
    a != b
        && models::find(adapter, model_name).is_some_and(|m| {
            is_agent_model_for_transport(m, a) && is_agent_model_for_transport(m, b)
        })
}

pub(crate) fn reported_serial(dev: &ReportedDevice) -> Option<&str> {
    dev.serial
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            (dev.transport == TransportKind::Usb)
                .then(|| extract_usb_device_key_serial(&dev.device_key))
                .flatten()
        })
}

/// Strict same-device matcher for merging two distinct transports (for example USB + Bluetooth
/// Classic, USB + Wi-Fi Direct, Bluetooth Classic + Wi-Fi Direct, or USB + BLE) reported by the
/// same agent into a single printer.
///
/// Requires distinct supported transports, `Confirmed` identification with identical `(adapter,
/// model)` supporting both transports, and non-empty full hardware serial numbers on both sides
/// matching under `lp_agent_proto::serial_matches_loose`. Never merges on partial SSID suffixes or
/// without explicit serial evidence.
pub fn devices_match_same_printer(a: &ReportedDevice, b: &ReportedDevice) -> bool {
    if a.transport == b.transport {
        return false;
    }
    if is_editor_lite(a) || is_editor_lite(b) {
        return false;
    }
    if a.identification_confidence != IdentificationConfidence::Confirmed
        || b.identification_confidence != IdentificationConfidence::Confirmed
    {
        return false;
    }
    let (Some(a_adapter), Some(b_adapter)) = (a.adapter.as_deref(), b.adapter.as_deref()) else {
        return false;
    };
    let (Some(a_model), Some(b_model)) = (a.model.as_deref(), b.model.as_deref()) else {
        return false;
    };
    if a_adapter != b_adapter
        || a_model != b_model
        || !is_dual_transport_model(a_adapter, a_model, a.transport, b.transport)
    {
        return false;
    }
    let (Some(sa), Some(sb)) = (reported_serial(a), reported_serial(b)) else {
        return false;
    };
    serial_matches_loose(sa, sb)
}

/// Checks whether a newly reported wireless (`BtClassic`, `WifiDirect`, or `Ble`) device provably
/// matches an already-persisted USB printer on the same agent (even when the USB cable is
/// currently unplugged) via the full serial embedded in its stored USB `device_key`.
pub(crate) fn bt_device_matches_stored_usb_printer(
    agent_id: &str,
    printer: &Printer,
    dev: &ReportedDevice,
) -> bool {
    if !matches!(
        dev.transport,
        TransportKind::BtClassic | TransportKind::WifiDirect | TransportKind::Ble
    ) || dev.identification_confidence != IdentificationConfidence::Confirmed
    {
        return false;
    }
    let Ok(ep) = printer.config.endpoint.parse::<AgentEndpoint>() else {
        return false;
    };
    if ep.agent_id != agent_id || ep.transport != TransportKind::Usb {
        return false;
    }
    if dev.adapter.as_deref() != Some(printer.config.adapter.as_str())
        || dev.model.as_deref() != Some(printer.config.model.as_str())
        || !is_dual_transport_model(
            &printer.config.adapter,
            &printer.config.model,
            TransportKind::Usb,
            dev.transport,
        )
    {
        return false;
    }
    let Some(stored_serial) = extract_usb_device_key_serial(&ep.device_key) else {
        return false;
    };
    let Some(wireless_serial) = reported_serial(dev) else {
        return false;
    };
    serial_matches_loose(stored_serial, wireless_serial)
}

/// Pure channel selector:
/// 1. If a print job is pinned to a channel on this printer, keep that channel (never switch mid-job).
/// 2. Prefer an online `Usb` channel.
/// 3. Fall back to an online `BtClassic` channel.
/// 4. Fall back to an online `WifiDirect` channel.
/// 5. Fall back to an online `Ble` channel.
/// 6. Fall back to the printer's stored primary endpoint when all channels are offline.
pub fn select_active_channel(
    channels: &[PrinterChannelView],
    pinned: Option<&ChannelKey>,
    primary: &AgentEndpoint,
) -> ChannelKey {
    if let Some(pin) = pinned {
        return pin.clone();
    }
    for preferred in [
        TransportKind::Usb,
        TransportKind::BtClassic,
        TransportKind::WifiDirect,
        TransportKind::Ble,
    ] {
        if let Some(ch) = channels
            .iter()
            .find(|c| c.transport == preferred && c.online)
        {
            return ChannelKey::new(ch.transport, ch.device_key.clone());
        }
    }
    ChannelKey::from_endpoint(primary)
}

/// Single authoritative platform predicate deciding whether `key` currently belongs to `printer`
/// in `session` and is verified to accept requests.
///
/// Shared by channel online display (`channels_for_printer_with_link`), probe, print, settings,
/// tape feed, cancel, and status/concurrency checks (`resolve_channel_with_link`).
///
/// Issues a [`ResolvedChannel`] proof ONLY when:
/// 1. `session.devices` currently reports `key` as `online == true` and NOT Editor Lite.
/// 2. `key` is NOT bound in `session.channel_to_printer` to a different printer.
/// 3. [`verify_reported_device_matches_printer`] returns `true` (positive evidence match).
/// 4. Captures the device's current per-session `identity_version` for pre-send lock verification.
pub(crate) fn verify_channel_belongs_to_printer_now(
    agent_id: &str,
    session: &LiveSession,
    printer: &Printer,
    identity: Option<&PrinterIdentityView>,
    key: &ChannelKey,
) -> Option<ResolvedChannel> {
    let dev = session.devices.get(key)?;
    if !dev.online || is_editor_lite(dev) {
        return None;
    }
    if session
        .channel_to_printer
        .get(key)
        .is_some_and(|bound_pid| bound_pid != &printer.id)
    {
        return None;
    }
    if !verify_reported_device_matches_printer(printer, identity, key, dev) {
        return None;
    }
    let identity_version = session.device_identity_version(key)?;
    Some(ResolvedChannel {
        agent_id: agent_id.to_owned(),
        transport: key.transport,
        device_key: key.device_key.clone(),
        adapter_id: dev.adapter_id.clone(),
        printer_id: printer.id.clone(),
        conn_id: session.conn_id,
        identity_version,
    })
}

/// Boolean convenience wrapper over [`verify_channel_belongs_to_printer_now`].
pub(crate) fn channel_belongs_to_printer_now(
    agent_id: &str,
    session: &LiveSession,
    printer: &Printer,
    identity: Option<&PrinterIdentityView>,
    key: &ChannelKey,
) -> bool {
    verify_channel_belongs_to_printer_now(agent_id, session, printer, identity, key).is_some()
}

fn collect_associated_channels_in_session(
    printer: &Printer,
    primary: &AgentEndpoint,
    manual_link: Option<&ManualChannelLink>,
    identity: Option<&PrinterIdentityView>,
    session: Option<&LiveSession>,
    pinned: Option<&ChannelKey>,
) -> Vec<ChannelKey> {
    let mut out = reconcile::persisted_channels_for_printer(printer, manual_link, identity);
    let mut seen: std::collections::HashSet<ChannelKey> =
        out.iter().map(ChannelKey::canonical).collect();
    let mut push = |key: ChannelKey| {
        if key.device_key.trim().is_empty() {
            return;
        }
        if seen.insert(key.canonical()) {
            out.push(key);
        }
    };
    push(ChannelKey::from_endpoint(primary));
    if let Some(session) = session
        && let Some(bound) = session.printer_to_channels.get(&printer.id)
    {
        for key in bound {
            push(key.clone());
        }
    }
    if let Some(pin) = pinned {
        push(pin.clone());
    }
    out
}

/// Computes the ordered channel list and active flag for one agent printer, including persisted
/// auto-merged channels and any persisted manual Bluetooth Classic link even while offline.
///
/// Every channel's `online` flag is decided strictly by [`channel_belongs_to_printer_now`].
pub(crate) fn channels_for_printer_with_link(
    state: &AppState,
    printer: &Printer,
    manual_link: Option<&ManualChannelLink>,
    identity: Option<&PrinterIdentityView>,
) -> Vec<PrinterChannelView> {
    let Ok(primary) = printer.config.endpoint.parse::<AgentEndpoint>() else {
        return Vec::new();
    };
    let (mut views, pinned) = {
        let sessions = state.agents.sessions.lock().expect("sessions lock");
        let pinned = state.agents.pinned_channel_for_printer_locked(&printer.id);
        let session = sessions.get(&primary.agent_id);
        let associated = collect_associated_channels_in_session(
            printer,
            &primary,
            manual_link,
            identity,
            session,
            pinned.as_ref(),
        );

        let mut list: Vec<PrinterChannelView> = associated
            .into_iter()
            .map(|k| {
                let online = session.is_some_and(|s| {
                    channel_belongs_to_printer_now(&primary.agent_id, s, printer, identity, &k)
                });
                PrinterChannelView {
                    transport: k.transport,
                    device_key: k.device_key,
                    online,
                    active: false,
                }
            })
            .collect();
        list.sort_by(|a, b| {
            transport_sort_rank(a.transport)
                .cmp(&transport_sort_rank(b.transport))
                .then_with(|| a.device_key.cmp(&b.device_key))
        });
        (list, pinned)
    };

    let active = select_active_channel(&views, pinned.as_ref(), &primary);
    for ch in &mut views {
        ch.active = ch.transport == active.transport && ch.device_key == active.device_key;
    }
    views
}

/// Computes the ordered channel list and active flag for one agent printer.
pub fn channels_for_printer(state: &AppState, printer: &Printer) -> Vec<PrinterChannelView> {
    let manual_link = channel_links::manual_link_for_printer(&state.store, &printer.id)
        .ok()
        .flatten();
    let identity = reconcile::read_printer_identity(&state.store, &printer.id)
        .ok()
        .flatten();
    channels_for_printer_with_link(state, printer, manual_link.as_ref(), identity.as_ref())
}

/// Resolves a verified [`ResolvedChannel`] using preloaded manual-link and identity views so
/// callers holding `Store::lock` never re-enter the database.
///
/// Fails closed without issuing a route whenever the agent is offline, no associated channel
/// passes [`verify_channel_belongs_to_printer_now`], or the currently reported device contradicts
/// `printer`'s bound identity.
pub fn resolve_channel_with_link(
    state: &AppState,
    printer: &Printer,
    manual_link: Option<&ManualChannelLink>,
    identity: Option<&PrinterIdentityView>,
) -> Result<ResolvedChannel> {
    let primary = parse_agent_endpoint(&printer.config.endpoint)?;
    let sessions = state.agents.sessions.lock().expect("sessions lock");
    let Some(session) = sessions.get(&primary.agent_id) else {
        anyhow::bail!("代理离线");
    };
    let pinned = state.agents.pinned_channel_for_printer_locked(&printer.id);
    let associated = collect_associated_channels_in_session(
        printer,
        &primary,
        manual_link,
        identity,
        Some(session),
        pinned.as_ref(),
    );

    if let Some(ref pin) = pinned {
        if let Some(route) = verify_channel_belongs_to_printer_now(
            &primary.agent_id,
            session,
            printer,
            identity,
            pin,
        ) {
            return Ok(route);
        }
    } else {
        let mut sorted = associated.clone();
        sorted.sort_by(|a, b| {
            transport_sort_rank(a.transport)
                .cmp(&transport_sort_rank(b.transport))
                .then_with(|| a.device_key.cmp(&b.device_key))
        });
        for key in &sorted {
            if let Some(route) = verify_channel_belongs_to_printer_now(
                &primary.agent_id,
                session,
                printer,
                identity,
                key,
            ) {
                return Ok(route);
            }
        }
    }

    let has_identity_conflict = associated.iter().any(|key| {
        session.devices.get(key).is_some_and(|dev| {
            dev.online
                && !is_editor_lite(dev)
                && !verify_reported_device_matches_printer(printer, identity, key, dev)
        })
    });
    if has_identity_conflict {
        anyhow::bail!("设备身份不匹配");
    }
    anyhow::bail!("设备未连接")
}

/// Resolves the concrete `(agent_id, transport, device_key, adapter_id)` to use for a probe,
/// print, or op.
pub fn resolve_channel(state: &AppState, printer: &Printer) -> Result<ResolvedChannel> {
    let manual_link = channel_links::manual_link_for_printer(&state.store, &printer.id)
        .ok()
        .flatten();
    let identity = reconcile::read_printer_identity(&state.store, &printer.id)
        .ok()
        .flatten();
    resolve_channel_with_link(state, printer, manual_link.as_ref(), identity.as_ref())
}

/// Returns `true` when an otherwise ready `agent://` printer is currently blocked by its agent's
/// concurrency cap occupied by another device/operation.
pub fn is_printer_agent_busy(
    state: &AppState,
    printer: &Printer,
    manual_link: Option<&ManualChannelLink>,
    identity: Option<&PrinterIdentityView>,
) -> bool {
    if !printer.config.endpoint.starts_with("agent://") {
        return false;
    }
    let Ok(ch) = resolve_channel_with_link(state, printer, manual_link, identity) else {
        return false;
    };
    let status_eligible = matches!(printer.status.as_str(), "ready" | "port_ready")
        || (matches!(printer.status.as_str(), "offline" | "unknown")
            && state
                .agents
                .reported_device(&ch.agent_id, ch.transport, &ch.device_key)
                .is_some_and(|d| d.online));
    if !status_eligible {
        return false;
    }
    state.agents.is_channel_agent_busy(
        &ch.agent_id,
        &printer.id,
        ch.transport,
        &ch.device_key,
        ch.adapter_id.as_deref(),
    )
}

/// Attaches channel views, active transport, manual-link flag, link candidates, and real-time
/// `"agent_busy"` status projection to serialized `agent://` printer objects.
pub(crate) fn enrich_printer_view_with_context(
    state: &AppState,
    printer: &Printer,
    mut value: Value,
    all_printers: &[Printer],
    manual_links: &HashMap<String, ManualChannelLink>,
    identities: &HashMap<String, PrinterIdentityView>,
) -> Value {
    if !printer.config.endpoint.starts_with("agent://") {
        return value;
    }
    let manual_link = manual_links.get(&printer.id);
    let identity = identities.get(&printer.id);
    let channels = channels_for_printer_with_link(state, printer, manual_link, identity);
    let active_transport = channels
        .iter()
        .find(|c| c.active)
        .map(|c| c.transport)
        .or_else(|| {
            printer
                .config
                .endpoint
                .parse::<AgentEndpoint>()
                .ok()
                .map(|ep| ep.transport)
        });
    let candidates = channel_links::candidates_for_printer(
        state,
        printer,
        all_printers,
        manual_links,
        identities,
    );
    let agent_busy = is_printer_agent_busy(state, printer, manual_link, identity);
    if let Some(obj) = value.as_object_mut() {
        if agent_busy {
            obj.insert("status".into(), json!("agent_busy"));
        }
        obj.insert("agent_channels".into(), json!(channels));
        if let Some(tr) = active_transport {
            obj.insert("active_transport".into(), json!(tr));
        }
        obj.insert("channel_link_manual".into(), json!(manual_link.is_some()));
        obj.insert("channel_link_candidates".into(), json!(candidates));
    }
    value
}

/// Attaches `agent_channels`, `active_transport`, `channel_link_manual`, and
/// `channel_link_candidates` to serialized `agent://` printer objects.
/// Non-agent printers are returned untouched.
pub fn enrich_printer_view(state: &AppState, printer: &Printer, value: Value) -> Value {
    if !printer.config.endpoint.starts_with("agent://") {
        return value;
    }
    let all_printers = state.store.printers().unwrap_or_default();
    let manual_links = channel_links::list_all_manual_links(&state.store).unwrap_or_default();
    let identities = reconcile::list_all_printer_identities(&state.store).unwrap_or_default();
    enrich_printer_view_with_context(
        state,
        printer,
        value,
        &all_printers,
        &manual_links,
        &identities,
    )
}

pub(crate) fn bind_channel_in_session(
    session: &mut LiveSession,
    key: ChannelKey,
    printer_id: &str,
) {
    if let Some(prev_pid) = session
        .channel_to_printer
        .insert(key.clone(), printer_id.to_owned())
        && prev_pid != printer_id
    {
        if let Some(prev_list) = session.printer_to_channels.get_mut(&prev_pid) {
            prev_list.retain(|k| k != &key);
            if prev_list.is_empty() {
                session.printer_to_channels.remove(&prev_pid);
            }
        }
        if let Some(prev_known) = session.known_printer_channels.get_mut(&prev_pid) {
            prev_known.remove(&key);
            if prev_known.is_empty() {
                session.known_printer_channels.remove(&prev_pid);
            }
        }
    }
    let list = session
        .printer_to_channels
        .entry(printer_id.to_owned())
        .or_default();
    if !list.contains(&key) {
        list.push(key.clone());
    }
    session
        .known_printer_channels
        .entry(printer_id.to_owned())
        .or_default()
        .insert(key);
}

/// Explicitly binds one `(transport, device_key)` channel to `printer_id` inside an online session
/// (used after manual Candidate, FBPL, or Editor Lite auto-registration) and returns the live
/// reported serial number when present so callers can persist it in the reconcile identity table.
pub fn bind_registered_channel(
    hub: &AgentHub,
    agent_id: &str,
    transport: TransportKind,
    device_key: &str,
    printer_id: &str,
) -> Option<String> {
    let mut sessions = hub.sessions.lock().expect("sessions lock");
    let session = sessions.get_mut(agent_id)?;
    let key = ChannelKey::new(transport, device_key);
    let serial = session
        .devices
        .get(&key)
        .and_then(|d| d.serial.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    bind_channel_in_session(session, key, printer_id);
    serial
}

#[cfg(test)]
#[path = "channels_tests.rs"]
mod tests;
