//! Dedicated SQLite persistence for per-printer agent identity, multi-channel bindings, explicit
//! cancellation state, reconciliation version tracking, and the single authoritative deletion
//! permit (`VerifiedPrinterDeletionEvidence`).
//!
//! Structural invariants:
//! - Lives in dedicated tables (`agent_printer_identities`, `agent_printer_channels`,
//!   `agent_reconcile_state`) completely outside `printers.data.capabilities`, so status probes,
//!   worker `merge_observed_update` writebacks, and ordinary printer edits can NEVER overwrite
//!   identity anchors, channel bindings, or cancellation evidence.
//! - This module is a PRIVATE submodule of `crate::agent::reconcile`, and every SQL write
//!   requires `&ReconcileIdentityWriteCap` (mintable ONLY inside `reconcile`). All external
//!   modules have read-only access via [`PrinterIdentityView`] or controlled lifecycle hooks
//!   exported by `reconcile`.
//! - Deletion of an agent printer during reconciliation requires a
//!   [`VerifiedPrinterDeletionEvidence`] token whose sole issuer is
//!   [`verify_printer_deletion_evidence_tx`].

use crate::{
    agent::{
        channel_links::ManualChannelLink,
        channels::{ChannelKey, extract_usb_device_key_serial},
    },
    model::{Printer, now},
    store::{Store, load_printer},
};
use anyhow::Result;
use lp_agent_proto::{AgentEndpoint, TransportKind};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

/// Unforgeable write-capability token mintable ONLY inside `crate::agent::reconcile`.
///
/// Every SQLite mutation against `agent_printer_identities`, `agent_printer_channels`, and
/// `agent_reconcile_state` requires a reference to this token.
pub(super) struct ReconcileIdentityWriteCap(());

impl ReconcileIdentityWriteCap {
    pub(super) fn mint() -> Self {
        Self(())
    }
}

/// Immutable read-only view of one persisted channel bound to an agent printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedChannelRecord {
    pub transport: TransportKind,
    pub device_key: String,
    pub channel_serial: Option<String>,
    pub last_selected_version: u64,
    pub cancel_id: Option<String>,
    pub cancel_version: Option<u64>,
}

/// Immutable read-only view of an agent printer's persisted identity anchors and channel set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrinterIdentityView {
    pub serial: Option<String>,
    pub channels: Vec<PersistedChannelRecord>,
}

impl PrinterIdentityView {
    pub fn has_channel(&self, key: &ChannelKey) -> bool {
        let wanted = key.canonical();
        !wanted.device_key.is_empty()
            && self.channels.iter().any(|ch| {
                ChannelKey::new(ch.transport, ch.device_key.clone()).canonical() == wanted
            })
    }

    pub fn channel_serial_for(&self, key: &ChannelKey) -> Option<&str> {
        let wanted = key.canonical();
        self.channels
            .iter()
            .find(|ch| ChannelKey::new(ch.transport, ch.device_key.clone()).canonical() == wanted)
            .and_then(|ch| ch.channel_serial.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

pub(super) fn transport_to_db(transport: TransportKind) -> &'static str {
    match transport {
        TransportKind::Usb => "usb",
        TransportKind::BtClassic => "bt_classic",
        TransportKind::Ble => "ble",
        TransportKind::WifiDirect => "wifi_direct",
    }
}

pub(super) fn transport_from_db(raw: &str) -> Option<TransportKind> {
    match raw {
        "usb" => Some(TransportKind::Usb),
        "bt_classic" => Some(TransportKind::BtClassic),
        "ble" => Some(TransportKind::Ble),
        "wifi_direct" => Some(TransportKind::WifiDirect),
        _ => None,
    }
}

/// Idempotently creates dedicated identity, channel, and reconcile-state tables while keeping
/// `SCHEMA_VERSION = 10`. Existing dev databases containing legacy `capabilities["agent_identity"]`
/// open cleanly; legacy JSON identity blobs are discarded (never read or written again).
pub(super) fn initialize_tables(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_printer_identities (
          printer_id TEXT PRIMARY KEY,
          agent_id TEXT NOT NULL,
          serial TEXT,
          updated_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS agent_printer_identities_agent
          ON agent_printer_identities(agent_id);
        CREATE TABLE IF NOT EXISTS agent_printer_channels (
          printer_id TEXT NOT NULL,
          agent_id TEXT NOT NULL,
          transport TEXT NOT NULL,
          canonical_device_key TEXT NOT NULL,
          device_key TEXT NOT NULL,
          channel_serial TEXT,
          last_selected_version INTEGER NOT NULL DEFAULT 0,
          cancel_id TEXT,
          cancel_version INTEGER,
          cancelled_at INTEGER,
          updated_at INTEGER NOT NULL,
          PRIMARY KEY (printer_id, transport, canonical_device_key)
        );
        CREATE INDEX IF NOT EXISTS agent_printer_channels_agent_lookup
          ON agent_printer_channels(agent_id, transport, canonical_device_key);
        CREATE TABLE IF NOT EXISTS agent_reconcile_state (
          agent_id TEXT PRIMARY KEY,
          last_selection_version INTEGER NOT NULL DEFAULT 0,
          selection_state_json TEXT NOT NULL,
          acked_cancellation_ids_json TEXT NOT NULL DEFAULT '[]',
          updated_at INTEGER NOT NULL
        );",
    )?;
    Ok(())
}

/// Reads the immutable identity & channel view for one printer from SQLite.
pub(crate) fn read_printer_identity(
    store: &Store,
    printer_id: &str,
) -> Result<Option<PrinterIdentityView>> {
    let c = store.lock()?;
    read_printer_identity_tx(&c, printer_id)
}

pub(crate) fn read_printer_identity_tx(
    c: &Connection,
    printer_id: &str,
) -> Result<Option<PrinterIdentityView>> {
    let serial_row: Option<Option<String>> = c
        .query_row(
            "SELECT serial FROM agent_printer_identities WHERE printer_id = ?1",
            [printer_id],
            |r| r.get(0),
        )
        .optional()?;
    let mut stmt = c.prepare(
        "SELECT transport, device_key, channel_serial, last_selected_version, cancel_id, cancel_version
         FROM agent_printer_channels
         WHERE printer_id = ?1
         ORDER BY transport, canonical_device_key",
    )?;
    let channels: Vec<PersistedChannelRecord> = stmt
        .query_map([printer_id], |r| {
            let tr_raw: String = r.get(0)?;
            let device_key: String = r.get(1)?;
            let channel_serial: Option<String> = r.get(2)?;
            let last_sel_i64: i64 = r.get(3)?;
            let cancel_id: Option<String> = r.get(4)?;
            let cancel_ver_i64: Option<i64> = r.get(5)?;
            Ok((
                tr_raw,
                device_key,
                channel_serial,
                last_sel_i64,
                cancel_id,
                cancel_ver_i64,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(
            |(tr_raw, device_key, channel_serial, last_sel_i64, cancel_id, cancel_ver_i64)| {
                let transport = transport_from_db(&tr_raw)?;
                Some(PersistedChannelRecord {
                    transport,
                    device_key,
                    channel_serial: clean_opt(channel_serial.as_deref()),
                    last_selected_version: u64::try_from(last_sel_i64).unwrap_or(0),
                    cancel_id: clean_opt(cancel_id.as_deref()),
                    cancel_version: cancel_ver_i64.and_then(|v| u64::try_from(v).ok()),
                })
            },
        )
        .collect();
    if serial_row.is_none() && channels.is_empty() {
        return Ok(None);
    }
    Ok(Some(PrinterIdentityView {
        serial: serial_row.flatten().and_then(|s| clean_opt(Some(&s))),
        channels,
    }))
}

/// Preloads all persisted printer identities & channels in one DB lock acquisition so callers
/// holding `Store::lock` later (such as `worker::claim_with`) never re-enter SQLite.
pub(crate) fn list_all_printer_identities(
    store: &Store,
) -> Result<HashMap<String, PrinterIdentityView>> {
    let c = store.lock()?;
    list_all_printer_identities_tx(&c)
}

pub(super) fn list_all_printer_identities_tx(
    c: &Connection,
) -> Result<HashMap<String, PrinterIdentityView>> {
    let mut map: HashMap<String, PrinterIdentityView> = HashMap::new();
    {
        let mut stmt = c.prepare("SELECT printer_id, serial FROM agent_printer_identities")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (pid, serial) in rows {
            map.entry(pid).or_default().serial = serial.and_then(|s| clean_opt(Some(&s)));
        }
    }
    {
        let mut stmt = c.prepare(
            "SELECT printer_id, transport, device_key, channel_serial, last_selected_version,
                    cancel_id, cancel_version
             FROM agent_printer_channels
             ORDER BY printer_id, transport, canonical_device_key",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (pid, tr_raw, device_key, channel_serial, last_sel_i64, cancel_id, cancel_ver_i64) in
            rows
        {
            let Some(transport) = transport_from_db(&tr_raw) else {
                continue;
            };
            map.entry(pid)
                .or_default()
                .channels
                .push(PersistedChannelRecord {
                    transport,
                    device_key,
                    channel_serial: clean_opt(channel_serial.as_deref()),
                    last_selected_version: u64::try_from(last_sel_i64).unwrap_or(0),
                    cancel_id: clean_opt(cancel_id.as_deref()),
                    cancel_version: cancel_ver_i64.and_then(|v| u64::try_from(v).ok()),
                });
        }
    }
    Ok(map)
}

fn clean_opt(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn push_unique_channel(
    list: &mut Vec<ChannelKey>,
    seen: &mut HashSet<ChannelKey>,
    key: ChannelKey,
) {
    if key.device_key.trim().is_empty() {
        return;
    }
    let canon = key.canonical();
    if seen.insert(canon) {
        list.push(key);
    }
}

/// Pure non-DB collection of all persisted channels for `printer` (primary endpoint, dedicated
/// `agent_printer_channels` rows, and optional manual BT channel link).
pub(crate) fn persisted_channels_for_printer(
    printer: &Printer,
    manual_link: Option<&ManualChannelLink>,
    identity: Option<&PrinterIdentityView>,
) -> Vec<ChannelKey> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let primary_ep = printer.config.endpoint.parse::<AgentEndpoint>().ok();
    if let Some(ref ep) = primary_ep {
        push_unique_channel(&mut out, &mut seen, ChannelKey::from_endpoint(ep));
    }
    if let Some(id) = identity {
        for ch in &id.channels {
            push_unique_channel(
                &mut out,
                &mut seen,
                ChannelKey::new(ch.transport, ch.device_key.clone()),
            );
        }
    }
    if let (Some(ep), Some(link)) = (primary_ep.as_ref(), manual_link)
        && link.agent_id == ep.agent_id
    {
        push_unique_channel(
            &mut out,
            &mut seen,
            ChannelKey::new(TransportKind::BtClassic, link.bt_device_key.clone()),
        );
    }
    out
}

/// Returns `true` when `key` matches `printer`'s primary endpoint or any durably persisted
/// channel in `agent_printer_channels`.
pub(crate) fn printer_has_persisted_channel(
    printer: &Printer,
    key: &ChannelKey,
    identity: Option<&PrinterIdentityView>,
) -> bool {
    let wanted = key.canonical();
    if wanted.device_key.is_empty() {
        return false;
    }
    if let Ok(ep) = printer.config.endpoint.parse::<AgentEndpoint>()
        && ChannelKey::from_endpoint(&ep).canonical() == wanted
    {
        return true;
    }
    identity.is_some_and(|id| id.has_channel(&wanted))
}

fn manual_bt_key_for_printer_tx(
    c: &Connection,
    printer_id: &str,
    agent_id: &str,
) -> Result<Option<String>> {
    let row: Option<(String, String)> = c
        .query_row(
            "SELECT agent_id, bt_device_key FROM agent_manual_channel_links WHERE printer_id = ?1",
            [printer_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(aid, bt)| (aid == agent_id).then_some(bt)))
}

pub(super) fn persisted_canonical_channels_tx(
    c: &Connection,
    printer: &Printer,
) -> Result<HashSet<ChannelKey>> {
    let Ok(ep) = printer.config.endpoint.parse::<AgentEndpoint>() else {
        return Ok(HashSet::new());
    };
    let mut set = HashSet::new();
    let primary = ChannelKey::from_endpoint(&ep).canonical();
    if !primary.device_key.is_empty() {
        set.insert(primary);
    }
    if let Some(id) = read_printer_identity_tx(c, &printer.id)? {
        for ch in id.channels {
            let canon = ChannelKey::new(ch.transport, ch.device_key).canonical();
            if !canon.device_key.is_empty() {
                set.insert(canon);
            }
        }
    }
    if let Some(bt_key) = manual_bt_key_for_printer_tx(c, &printer.id, &ep.agent_id)? {
        let canon = ChannelKey::new(TransportKind::BtClassic, bt_key).canonical();
        if !canon.device_key.is_empty() {
            set.insert(canon);
        }
    }
    Ok(set)
}

pub(super) fn upsert_identity_row_tx(
    tx: &Connection,
    printer_id: &str,
    agent_id: &str,
    serial: Option<&str>,
    _cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    let clean_sn = clean_opt(serial);
    let ts = now();
    tx.execute(
        "INSERT INTO agent_printer_identities(printer_id, agent_id, serial, updated_at)
         VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(printer_id) DO UPDATE SET
           agent_id = excluded.agent_id,
           serial = CASE
             WHEN agent_printer_identities.serial IS NOT NULL
                  AND TRIM(agent_printer_identities.serial) != ''
             THEN agent_printer_identities.serial
             ELSE excluded.serial
           END,
           updated_at = excluded.updated_at",
        params![printer_id, agent_id, clean_sn, ts],
    )?;
    Ok(())
}

fn current_selected_version_for_channel_tx(
    tx: &Connection,
    agent_id: &str,
    canon: &ChannelKey,
) -> u64 {
    let row = tx
        .query_row(
            "SELECT last_selection_version, selection_state_json
             FROM agent_reconcile_state
             WHERE agent_id = ?1",
            [agent_id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .ok();
    let Some((ver_i64, state_json)) = row else {
        return 0;
    };
    let ver = u64::try_from(ver_i64).unwrap_or(0);
    if ver == 0 {
        return 0;
    }
    let Ok(proto) = serde_json::from_str::<lp_agent_proto::AgentSelectionState>(&state_json) else {
        return 0;
    };
    let is_selected = proto.selected_devices().is_some_and(|refs| {
        refs.iter()
            .any(|r| ChannelKey::new(r.transport, r.device_key.clone()).canonical() == *canon)
    });
    if is_selected { ver } else { 0 }
}

fn upsert_channel_row_tx(
    tx: &Connection,
    printer_id: &str,
    agent_id: &str,
    channel: &ChannelKey,
    channel_serial: Option<&str>,
    _cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    let trimmed = channel.device_key.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let canon = channel.canonical();
    let tr = transport_to_db(canon.transport);
    let clean_sn = clean_opt(channel_serial);
    let sel_ver = i64::try_from(current_selected_version_for_channel_tx(
        tx, agent_id, &canon,
    ))
    .unwrap_or(i64::MAX);
    let ts = now();
    tx.execute(
        "INSERT INTO agent_printer_channels(
           printer_id, agent_id, transport, canonical_device_key, device_key,
           channel_serial, last_selected_version, cancel_id, cancel_version,
           cancelled_at, updated_at
         ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, NULL, NULL, ?8)
         ON CONFLICT(printer_id, transport, canonical_device_key) DO UPDATE SET
           agent_id = excluded.agent_id,
           device_key = excluded.device_key,
           channel_serial = CASE
             WHEN agent_printer_channels.channel_serial IS NOT NULL
                  AND TRIM(agent_printer_channels.channel_serial) != ''
             THEN agent_printer_channels.channel_serial
             ELSE excluded.channel_serial
           END,
           last_selected_version = MAX(agent_printer_channels.last_selected_version, excluded.last_selected_version),
           updated_at = excluded.updated_at",
        params![
            printer_id,
            agent_id,
            tr,
            canon.device_key,
            trimmed,
            clean_sn,
            sel_ver,
            ts
        ],
    )?;
    Ok(())
}

/// Durably records a verified channel binding and optional hardware serial in the dedicated
/// identity/channel tables without ever touching `printers.data.capabilities`.
pub(super) fn record_printer_identity_binding(
    store: &Store,
    printer_id: &str,
    channel: Option<&ChannelKey>,
    serial: Option<&str>,
    cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    let c = store.lock()?;
    let tx = c.unchecked_transaction()?;
    record_printer_identity_binding_tx(&tx, printer_id, channel, serial, cap)?;
    tx.commit()?;
    Ok(())
}

pub(super) fn record_printer_identity_binding_tx(
    tx: &Connection,
    printer_id: &str,
    channel: Option<&ChannelKey>,
    serial: Option<&str>,
    cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    let Some(printer) = load_printer(tx, printer_id)? else {
        return Ok(());
    };
    record_printer_identity_binding_for_printer_tx(tx, &printer, channel, serial, cap)
}

pub(super) fn record_printer_identity_binding_for_printer_tx(
    tx: &Connection,
    printer: &Printer,
    channel: Option<&ChannelKey>,
    serial: Option<&str>,
    cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    let Ok(ep) = printer.config.endpoint.parse::<AgentEndpoint>() else {
        return Ok(());
    };
    let primary = ChannelKey::from_endpoint(&ep);
    let clean_serial = clean_opt(serial);

    upsert_identity_row_tx(tx, &printer.id, &ep.agent_id, clean_serial.as_deref(), cap)?;

    // Ensure primary endpoint channel exists in `agent_printer_channels`. Only attach the reported
    // `serial` onto the primary row when recording the primary channel itself (not a peer channel
    // such as BT/Wi-Fi). Never synthesize a sanitized `-sn-` key fragment into `channel_serial`
    // before the actual `dev.serial` arrives.
    let primary_canon = primary.canonical();
    let is_primary_target = channel.is_none_or(|ch| ch.canonical() == primary_canon);
    let primary_ch_serial = if is_primary_target {
        clean_serial.as_deref()
    } else {
        None
    };
    upsert_channel_row_tx(
        tx,
        &printer.id,
        &ep.agent_id,
        &primary,
        primary_ch_serial,
        cap,
    )?;

    if let Some(ch) = channel
        && ch.canonical() != primary_canon
    {
        upsert_channel_row_tx(
            tx,
            &printer.id,
            &ep.agent_id,
            ch,
            clean_serial.as_deref(),
            cap,
        )?;
    }
    Ok(())
}

/// Merges persisted identity anchors and channel lists when manually linking a BT printer into a
/// kept USB printer inside `channel_links_merge::merge_printers_tx`.
pub(super) fn merge_printer_identities_tx(
    tx: &Connection,
    kept_usb: &Printer,
    absorbed_bt: &Printer,
    bt_device_key: &str,
    cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    let Ok(usb_ep) = kept_usb.config.endpoint.parse::<AgentEndpoint>() else {
        return Ok(());
    };
    let usb_id_view = read_printer_identity_tx(tx, &kept_usb.id)?;
    let bt_id_view = read_printer_identity_tx(tx, &absorbed_bt.id)?;

    let usb_sn = usb_id_view
        .as_ref()
        .and_then(|v| v.serial.clone())
        .or_else(|| {
            (usb_ep.transport == TransportKind::Usb)
                .then(|| extract_usb_device_key_serial(&usb_ep.device_key).map(str::to_owned))
                .flatten()
        });
    let bt_sn = bt_id_view.as_ref().and_then(|v| v.serial.clone());
    let merged_sn = usb_sn.or(bt_sn);

    upsert_identity_row_tx(
        tx,
        &kept_usb.id,
        &usb_ep.agent_id,
        merged_sn.as_deref(),
        cap,
    )?;

    // Preserve kept USB's primary channel.
    let usb_primary = ChannelKey::from_endpoint(&usb_ep);
    let usb_primary_sn = (usb_primary.transport == TransportKind::Usb)
        .then(|| extract_usb_device_key_serial(&usb_primary.device_key))
        .flatten();
    upsert_channel_row_tx(
        tx,
        &kept_usb.id,
        &usb_ep.agent_id,
        &usb_primary,
        usb_primary_sn,
        cap,
    )?;

    // Copy absorbed BT printer's persisted channels (preserving each channel's own channel_serial;
    // manually linked BT without serial keeps channel_serial = None!).
    if let Some(ref bt_view) = bt_id_view {
        for ch in &bt_view.channels {
            let ck = ChannelKey::new(ch.transport, ch.device_key.clone());
            upsert_channel_row_tx(
                tx,
                &kept_usb.id,
                &usb_ep.agent_id,
                &ck,
                ch.channel_serial.as_deref(),
                cap,
            )?;
        }
    }
    if let Ok(bt_ep) = absorbed_bt.config.endpoint.parse::<AgentEndpoint>() {
        let bt_primary = ChannelKey::from_endpoint(&bt_ep);
        upsert_channel_row_tx(tx, &kept_usb.id, &usb_ep.agent_id, &bt_primary, None, cap)?;
    }
    let linked_bt = ChannelKey::new(TransportKind::BtClassic, bt_device_key);
    upsert_channel_row_tx(tx, &kept_usb.id, &usb_ep.agent_id, &linked_bt, None, cap)?;

    delete_printer_identity_tx(tx, &absorbed_bt.id, cap)?;
    Ok(())
}

/// Removes an unlinked manual channel from `agent_printer_channels`.
pub(super) fn remove_channel_from_identity_tx(
    tx: &Connection,
    printer_id: &str,
    channel: &ChannelKey,
    _cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    let canon = channel.canonical();
    if canon.device_key.is_empty() {
        return Ok(());
    }
    tx.execute(
        "DELETE FROM agent_printer_channels
         WHERE printer_id = ?1 AND transport = ?2 AND canonical_device_key = ?3",
        params![
            printer_id,
            transport_to_db(canon.transport),
            canon.device_key
        ],
    )?;
    Ok(())
}

/// Removes all dedicated identity and channel rows for `printer_id`.
pub(super) fn delete_printer_identity_tx(
    tx: &Connection,
    printer_id: &str,
    _cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    tx.execute(
        "DELETE FROM agent_printer_channels WHERE printer_id = ?1",
        [printer_id],
    )?;
    tx.execute(
        "DELETE FROM agent_printer_identities WHERE printer_id = ?1",
        [printer_id],
    )?;
    Ok(())
}

/// Removes all dedicated identity, channel, and reconcile-state rows for an uninstalled `agent_id`.
pub(super) fn delete_agent_identities_tx(
    tx: &Connection,
    agent_id: &str,
    _cap: &ReconcileIdentityWriteCap,
) -> Result<()> {
    tx.execute(
        "DELETE FROM agent_printer_channels WHERE agent_id = ?1",
        [agent_id],
    )?;
    tx.execute(
        "DELETE FROM agent_printer_identities WHERE agent_id = ?1",
        [agent_id],
    )?;
    tx.execute(
        "DELETE FROM agent_reconcile_state WHERE agent_id = ?1",
        [agent_id],
    )?;
    Ok(())
}
