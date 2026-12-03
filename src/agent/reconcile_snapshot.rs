//! Deletion evidence verification and single-transaction versioned selection snapshot
//! reconciliation (`agent.selection_snapshot`).
//!
//! Private submodule of `crate::agent::reconcile` sharing [`ReconcileIdentityWriteCap`] so no
//! module outside `reconcile` can forge deletion permits or mutate identity/channel/reconcile
//! tables.

use super::{
    identity_store::{
        ReconcileIdentityWriteCap, delete_printer_identity_tx, list_all_printer_identities_tx,
        persisted_canonical_channels_tx, read_printer_identity_tx, transport_to_db,
        upsert_identity_row_tx,
    },
    known_printer_serial, reported_device_conflicts_with_printer,
};
use crate::{
    AppState,
    agent::{channels::ChannelKey, hub::SessionSelectionState},
    model::{Printer, now, unresolved},
    store::{Store, audit, load_printer, save_printer},
};
use anyhow::Result;
use lp_agent_proto::{
    AgentSelectionSnapshot, AgentSelectionState, MessageBody, PlatformCancellationAck,
    ReportedDevice, SelectedDeviceRef, serial_matches_loose,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

const MAX_PERSISTED_ACKED_IDS: usize = 256;

/// Unforgeable deletion evidence issued ONLY by [`verify_printer_deletion_evidence_tx`].
#[derive(Debug, Clone)]
pub(crate) struct VerifiedPrinterDeletionEvidence {
    printer_id: String,
}

impl VerifiedPrinterDeletionEvidence {
    pub(crate) fn printer_id(&self) -> &str {
        &self.printer_id
    }
}

enum SnapshotTxOutcome {
    /// Agent removed or missing; ignore completely.
    Ignore,
    /// `Unknown` or `selection_version == 0`: zero DB mutations/deletions/acks; update display to Unknown.
    UnknownFailClosed,
    /// `selection_version < last_selection_version`: total NO-OP (DB, display, and acks untouched).
    StaleIgnored,
    /// `selection_version == last_selection_version`: zero DB mutations; sync display and re-ack
    /// only IDs previously durably acknowledged at or before this version.
    DuplicateReplay {
        display_selection: SessionSelectionState,
        reack_ids: Vec<String>,
        version: u64,
    },
    /// `selection_version > last_selection_version`: durably applied in one SQLite transaction.
    Applied {
        display_selection: SessionSelectionState,
        acked_ids: Vec<String>,
        deleted_printer_ids: Vec<String>,
        version: u64,
    },
}

struct PersistedReconcileState {
    last_selection_version: u64,
    selection_state: SessionSelectionState,
    acked_ids: Vec<String>,
}

fn read_reconcile_state_tx(c: &Connection, agent_id: &str) -> Result<PersistedReconcileState> {
    let row = c
        .query_row(
            "SELECT last_selection_version, selection_state_json, acked_cancellation_ids_json
             FROM agent_reconcile_state
             WHERE agent_id = ?1",
            [agent_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((ver_i64, sel_json, acked_json)) = row else {
        return Ok(PersistedReconcileState {
            last_selection_version: 0,
            selection_state: SessionSelectionState::Unknown,
            acked_ids: Vec::new(),
        });
    };
    let last_selection_version = u64::try_from(ver_i64).unwrap_or(0);
    let selection_state = serde_json::from_str::<AgentSelectionState>(&sel_json)
        .map(SessionSelectionState::from_proto)
        .unwrap_or(SessionSelectionState::Unknown);
    let acked_ids = serde_json::from_str::<Vec<String>>(&acked_json).unwrap_or_default();
    Ok(PersistedReconcileState {
        last_selection_version,
        selection_state,
        acked_ids,
    })
}

/// Reads the last durably applied selection display state for `agent_id` (used when initializing
/// a freshly connected WebSocket session before its first `agent.selection_snapshot` arrives).
pub(crate) fn read_agent_reconcile_selection(
    store: &Store,
    agent_id: &str,
) -> SessionSelectionState {
    let Ok(c) = store.lock() else {
        return SessionSelectionState::Unknown;
    };
    read_reconcile_state_tx(&c, agent_id)
        .map(|s| s.selection_state)
        .unwrap_or(SessionSelectionState::Unknown)
}

fn active_cancelled_canonical_channels_tx(
    c: &Connection,
    printer_id: &str,
) -> Result<HashSet<ChannelKey>> {
    let mut set = HashSet::new();
    if let Some(id) = read_printer_identity_tx(c, printer_id)? {
        for ch in id.channels {
            let has_cancel = ch.cancel_id.as_deref().is_some_and(|s| !s.is_empty());
            let version_ok = ch.cancel_version.unwrap_or(0) >= ch.last_selected_version;
            if has_cancel && version_ok {
                let canon = ChannelKey::new(ch.transport, ch.device_key).canonical();
                if !canon.device_key.is_empty() {
                    set.insert(canon);
                }
            }
        }
    }
    Ok(set)
}

fn unresolved_job_count_tx(c: &Connection, printer_id: &str) -> Result<usize> {
    let mut stmt = c.prepare("SELECT status FROM jobs WHERE printer_id = ?1")?;
    let statuses = stmt
        .query_map([printer_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(statuses.iter().filter(|s| unresolved(s)).count())
}

/// Returns `true` iff `printer` has a non-empty persisted channel set and EVERY persisted channel
/// has a durable active explicit cancellation record (`cancel_version >= last_selected_version`).
pub(super) fn all_persisted_channels_cancelled_tx(
    c: &Connection,
    printer: &Printer,
) -> Result<bool> {
    let persisted = persisted_canonical_channels_tx(c, printer)?;
    if persisted.is_empty() {
        return Ok(false);
    }
    let cancelled = active_cancelled_canonical_channels_tx(c, &printer.id)?;
    Ok(persisted.iter().all(|ch| cancelled.contains(ch)))
}

/// SOLE issuer of [`VerifiedPrinterDeletionEvidence`] across the entire platform.
pub(super) fn verify_printer_deletion_evidence_tx(
    c: &Connection,
    printer_id: &str,
) -> Result<Option<VerifiedPrinterDeletionEvidence>> {
    let Some(printer) = load_printer(c, printer_id)? else {
        return Ok(None);
    };
    if !all_persisted_channels_cancelled_tx(c, &printer)? {
        return Ok(None);
    }
    if unresolved_job_count_tx(c, printer_id)? > 0 {
        return Ok(None);
    }
    Ok(Some(VerifiedPrinterDeletionEvidence {
        printer_id: printer.id,
    }))
}

/// SOLE agent-reconciliation deletion sink.
pub(super) fn delete_printer_with_evidence_tx(
    tx: &Connection,
    evidence: VerifiedPrinterDeletionEvidence,
    cap: &ReconcileIdentityWriteCap,
) -> Result<bool> {
    let printer_id = evidence.printer_id();
    let deleted = tx.execute("DELETE FROM printers WHERE id = ?1", [printer_id])?;
    if deleted == 0 {
        return Ok(false);
    }
    tx.execute(
        "DELETE FROM printer_print_preferences WHERE printer_id = ?1",
        [printer_id],
    )?;
    tx.execute(
        "DELETE FROM agent_manual_channel_links WHERE printer_id = ?1",
        [printer_id],
    )?;
    delete_printer_identity_tx(tx, printer_id, cap)?;
    audit(
        tx,
        "printer.deleted",
        printer_id,
        "代理已明确取消该设备全部通道上报，自动删除并保留历史任务",
    )?;
    Ok(true)
}

pub(super) fn maybe_delete_cancelled_printer_tx(
    tx: &Connection,
    printer_id: &str,
    cap: &ReconcileIdentityWriteCap,
) -> Result<bool> {
    let Some(evidence) = verify_printer_deletion_evidence_tx(tx, printer_id)? else {
        return Ok(false);
    };
    delete_printer_with_evidence_tx(tx, evidence, cap)
}

pub(super) fn maybe_delete_cancelled_printer(
    store: &Store,
    printer_id: &str,
    cap: &ReconcileIdentityWriteCap,
) -> Result<bool> {
    let c = store.lock()?;
    let tx = c.unchecked_transaction()?;
    let deleted = maybe_delete_cancelled_printer_tx(&tx, printer_id, cap)?;
    tx.commit()?;
    Ok(deleted)
}

fn selected_ref_conflicts_with_printer(
    printer: &Printer,
    identity: Option<&super::PrinterIdentityView>,
    sel_ref: &SelectedDeviceRef,
) -> bool {
    if let Some(adapter) = sel_ref
        .adapter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && adapter != printer.config.adapter
    {
        return true;
    }
    if let Some(model) = sel_ref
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
        sel_ref
            .serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) && !serial_matches_loose(&expected_sn, incoming_sn)
    {
        return true;
    }
    false
}

fn channel_last_selected_version_tx(
    tx: &Connection,
    printer_id: &str,
    canon: &ChannelKey,
) -> Result<u64> {
    let row: Option<i64> = tx
        .query_row(
            "SELECT last_selected_version
             FROM agent_printer_channels
             WHERE printer_id = ?1 AND transport = ?2 AND canonical_device_key = ?3",
            params![
                printer_id,
                transport_to_db(canon.transport),
                canon.device_key
            ],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.and_then(|v| u64::try_from(v).ok()).unwrap_or(0))
}

fn merge_persisted_acked_ids(mut existing: Vec<String>, newly_acked: &[String]) -> Vec<String> {
    let mut seen: HashSet<String> = existing.iter().cloned().collect();
    for id in newly_acked {
        if seen.insert(id.clone()) {
            existing.push(id.clone());
        }
    }
    if existing.len() > MAX_PERSISTED_ACKED_IDS {
        let drop_n = existing.len() - MAX_PERSISTED_ACKED_IDS;
        existing.drain(..drop_n);
    }
    existing
}

fn apply_selection_snapshot_tx(
    store: &Store,
    agent_id: &str,
    snapshot: &AgentSelectionSnapshot,
    live_devices: &HashMap<ChannelKey, ReportedDevice>,
    pinned_printer_ids: &HashSet<String>,
    cap: &ReconcileIdentityWriteCap,
) -> Result<SnapshotTxOutcome> {
    let c = store.lock()?;
    let tx = c.unchecked_transaction()?;

    // Verify `agent_id` is an active registered agent.
    let agent_active: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM agents WHERE agent_id = ?1 AND removed_at IS NULL",
            [agent_id],
            |r| r.get(0),
        )
        .optional()?;
    if agent_active.is_none() {
        return Ok(SnapshotTxOutcome::Ignore);
    }

    let prev = read_reconcile_state_tx(&tx, agent_id)?;
    let parsed_selection = SessionSelectionState::from_proto(snapshot.selection.clone());

    if matches!(parsed_selection, SessionSelectionState::Unknown) || snapshot.selection_version == 0
    {
        return Ok(SnapshotTxOutcome::UnknownFailClosed);
    }

    let v = snapshot.selection_version;
    if v < prev.last_selection_version {
        return Ok(SnapshotTxOutcome::StaleIgnored);
    }

    if v == prev.last_selection_version {
        let prev_acked: HashSet<&str> = prev.acked_ids.iter().map(String::as_str).collect();
        let mut seen = HashSet::new();
        let mut reack_ids = Vec::new();
        for cancel in &snapshot.pending_cancellations {
            let id = cancel.id.trim();
            if !id.is_empty() && prev_acked.contains(id) && seen.insert(id.to_owned()) {
                reack_ids.push(id.to_owned());
            }
        }
        return Ok(SnapshotTxOutcome::DuplicateReplay {
            display_selection: prev.selection_state,
            reack_ids,
            version: v,
        });
    }

    let v_i64 = i64::try_from(v).unwrap_or(i64::MAX);
    let ts = now();

    let mut selected_map: HashMap<ChannelKey, &SelectedDeviceRef> = HashMap::new();
    if let SessionSelectionState::Known {
        ref selected_refs, ..
    } = parsed_selection
    {
        for r in selected_refs {
            let canon = ChannelKey::new(r.transport, r.device_key.clone()).canonical();
            if !canon.device_key.is_empty() {
                selected_map.entry(canon).or_insert(r);
            }
        }
    }

    let prefix = format!("agent://{agent_id}/");
    let mut printers: Vec<Printer> = {
        let mut stmt = tx.prepare("SELECT data FROM printers")?;
        stmt.query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter_map(|raw| serde_json::from_str::<Printer>(&raw).ok())
            .filter(|p| p.config.endpoint.starts_with(&prefix))
            .collect()
    };

    let identities = list_all_printer_identities_tx(&tx)?;
    let mut persisted_by_printer: HashMap<String, HashSet<ChannelKey>> =
        HashMap::with_capacity(printers.len());
    let mut channel_to_printers: HashMap<ChannelKey, Vec<String>> = HashMap::new();
    for p in &printers {
        let persisted = persisted_canonical_channels_tx(&tx, p)?;
        for ch in &persisted {
            channel_to_printers
                .entry(ch.clone())
                .or_default()
                .push(p.id.clone());
        }
        persisted_by_printer.insert(p.id.clone(), persisted);
    }

    // Phase 1: Determine every channel that is positively selected in version `v`.
    // Updates `last_selected_version = MAX(existing, v)` and clears any earlier cancellation.
    for printer in &mut printers {
        let identity = identities.get(&printer.id);
        let Some(persisted) = persisted_by_printer.get(&printer.id) else {
            continue;
        };
        let mut cleared_cancel_on_printer = false;
        for canon in persisted {
            let Some(sel_ref) = selected_map.get(canon) else {
                continue;
            };
            if selected_ref_conflicts_with_printer(printer, identity, sel_ref) {
                continue;
            }
            if live_devices
                .get(canon)
                .is_some_and(|dev| reported_device_conflicts_with_printer(printer, identity, dev))
            {
                continue;
            }
            upsert_identity_row_tx(&tx, &printer.id, agent_id, None, cap)?;
            tx.execute(
                "INSERT INTO agent_printer_channels(
                   printer_id, agent_id, transport, canonical_device_key, device_key,
                   channel_serial, last_selected_version, cancel_id, cancel_version,
                   cancelled_at, updated_at
                 ) VALUES(?1, ?2, ?3, ?4, ?5, NULL, ?6, NULL, NULL, NULL, ?7)
                 ON CONFLICT(printer_id, transport, canonical_device_key) DO UPDATE SET
                   agent_id = excluded.agent_id,
                   last_selected_version = MAX(agent_printer_channels.last_selected_version, excluded.last_selected_version),
                   cancel_id = NULL,
                   cancel_version = NULL,
                   cancelled_at = NULL,
                   updated_at = excluded.updated_at",
                params![
                    printer.id,
                    agent_id,
                    transport_to_db(canon.transport),
                    canon.device_key,
                    sel_ref.device_key.trim(),
                    v_i64,
                    ts
                ],
            )?;
            cleared_cancel_on_printer = true;
        }
        if cleared_cancel_on_printer
            && printer.status == "offline"
            && printer.last_error.as_deref() == Some("已取消上报")
        {
            printer.last_error = Some("设备未连接".into());
            save_printer(&tx, printer)?;
        }
    }

    // Phase 2: Validate and apply explicit cancellations belonging to this agent.
    // Rejects forged, cross-agent, unregistered, contradictory, unversioned, future-versioned,
    // or obsolete (`cancel.selection_version < channel.last_selected_version`) cancellations.
    let prev_acked_set: HashSet<&str> = prev.acked_ids.iter().map(String::as_str).collect();
    let mut seen_cancel_ids = HashSet::new();
    let mut acked_ids = Vec::new();
    for cancel in &snapshot.pending_cancellations {
        let id = cancel.id.trim();
        let dk = cancel.device_key.trim();
        if id.is_empty() || dk.is_empty() || !seen_cancel_ids.insert(id.to_owned()) {
            continue;
        }
        if cancel.selection_version == 0 || cancel.selection_version > v {
            continue;
        }
        let canon = ChannelKey::new(cancel.transport, dk.to_owned()).canonical();
        if canon.device_key.is_empty() || selected_map.contains_key(&canon) {
            continue;
        }

        if let Some(pids) = channel_to_printers.get(&canon) {
            let mut applied_any = false;
            let cancel_v_i64 = i64::try_from(cancel.selection_version).unwrap_or(i64::MAX);
            for pid in pids {
                let last_sel = channel_last_selected_version_tx(&tx, pid, &canon)?;
                if cancel.selection_version < last_sel {
                    // Explicit cancellation predates the latest version where this channel was selected.
                    continue;
                }
                upsert_identity_row_tx(&tx, pid, agent_id, None, cap)?;
                tx.execute(
                    "INSERT INTO agent_printer_channels(
                       printer_id, agent_id, transport, canonical_device_key, device_key,
                       channel_serial, last_selected_version, cancel_id, cancel_version,
                       cancelled_at, updated_at
                     ) VALUES(?1, ?2, ?3, ?4, ?5, NULL, 0, ?6, ?7, ?8, ?9)
                     ON CONFLICT(printer_id, transport, canonical_device_key) DO UPDATE SET
                       agent_id = excluded.agent_id,
                       cancel_id = excluded.cancel_id,
                       cancel_version = excluded.cancel_version,
                       cancelled_at = excluded.cancelled_at,
                       updated_at = excluded.updated_at",
                    params![
                        pid,
                        agent_id,
                        transport_to_db(canon.transport),
                        canon.device_key,
                        dk,
                        id,
                        cancel_v_i64,
                        cancel.cancelled_at,
                        ts
                    ],
                )?;
                applied_any = true;
            }
            if applied_any {
                acked_ids.push(id.to_owned());
            }
        } else if prev_acked_set.contains(id)
            && cancel.selection_version <= prev.last_selection_version
        {
            // Already durably processed & acknowledged in an earlier snapshot whose ACK was lost
            // before an unrelated selection edit bumped disk revision.
            acked_ids.push(id.to_owned());
        }
    }

    // Phase 3: Evaluate deletion ONLY AFTER both selected channels and explicit cancellations for
    // version `v` have been reconciled inside this transaction.
    let mut deleted_printer_ids = Vec::new();
    for printer in &mut printers {
        let pinned = pinned_printer_ids.contains(&printer.id);
        if !pinned
            && let Some(evidence) = verify_printer_deletion_evidence_tx(&tx, &printer.id)?
            && delete_printer_with_evidence_tx(&tx, evidence, cap)?
        {
            deleted_printer_ids.push(printer.id.clone());
            continue;
        }
        if all_persisted_channels_cancelled_tx(&tx, printer)?
            && (printer.status != "offline" || printer.last_error.as_deref() != Some("已取消上报"))
        {
            printer.status = "offline".into();
            printer.last_error = Some("已取消上报".into());
            save_printer(&tx, printer)?;
        }
    }

    // Phase 4: Persist monotonically advancing reconcile state in the same transaction.
    let merged_acked = merge_persisted_acked_ids(prev.acked_ids, &acked_ids);
    let selection_state_json = serde_json::to_string(&snapshot.selection)?;
    let acked_json = serde_json::to_string(&merged_acked)?;
    tx.execute(
        "INSERT INTO agent_reconcile_state(
           agent_id, last_selection_version, selection_state_json,
           acked_cancellation_ids_json, updated_at
         ) VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(agent_id) DO UPDATE SET
           last_selection_version = excluded.last_selection_version,
           selection_state_json = excluded.selection_state_json,
           acked_cancellation_ids_json = excluded.acked_cancellation_ids_json,
           updated_at = excluded.updated_at",
        params![agent_id, v_i64, selection_state_json, acked_json, ts],
    )?;

    tx.commit()?;
    Ok(SnapshotTxOutcome::Applied {
        display_selection: parsed_selection,
        acked_ids,
        deleted_printer_ids,
        version: v,
    })
}

/// Reconciles one atomic, versioned [`AgentSelectionSnapshot`] sent by `agent_id` on `conn_id`.
///
/// Guarantees:
/// - Selected channels, explicit cancellations, deletion evaluation, and `last_selection_version`
///   all execute inside ONE SQLite transaction.
/// - Stale/older snapshots (`selection_version < last_selection_version`) are complete no-ops.
/// - `Unknown` or `selection_version == 0` snapshots fail closed with zero mutations or deletions.
/// - `PlatformCancellationAck` is emitted only after SQLite commit and only for validated IDs.
pub fn reconcile_selection_snapshot(
    state: &AppState,
    agent_id: &str,
    conn_id: u64,
    snapshot: AgentSelectionSnapshot,
) {
    let (pinned_printer_ids, live_devices) = {
        let mut sessions = state.agents.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get_mut(agent_id) else {
            return;
        };
        if session.conn_id != conn_id {
            return;
        }
        session.last_seen_at = now();
        let live: HashMap<ChannelKey, ReportedDevice> = session
            .devices
            .iter()
            .map(|(k, d)| (k.canonical(), d.clone()))
            .collect();
        (state.agents.active_printer_ids_locked(), live)
    };

    let cap = ReconcileIdentityWriteCap::mint();
    let Ok(outcome) = apply_selection_snapshot_tx(
        &state.store,
        agent_id,
        &snapshot,
        &live_devices,
        &pinned_printer_ids,
        &cap,
    ) else {
        return;
    };

    match outcome {
        SnapshotTxOutcome::Ignore | SnapshotTxOutcome::StaleIgnored => {}
        SnapshotTxOutcome::UnknownFailClosed => {
            state.agents.set_session_selection_state(
                agent_id,
                conn_id,
                SessionSelectionState::Unknown,
            );
        }
        SnapshotTxOutcome::DuplicateReplay {
            display_selection,
            reack_ids,
            version,
        } => {
            state
                .agents
                .set_session_selection_state(agent_id, conn_id, display_selection);
            if !reack_ids.is_empty() {
                state.agents.send_notification(
                    agent_id,
                    conn_id,
                    MessageBody::PlatformCancellationAck(PlatformCancellationAck {
                        cancellation_ids: reack_ids,
                        selection_version: version,
                    }),
                );
            }
        }
        SnapshotTxOutcome::Applied {
            display_selection,
            acked_ids,
            deleted_printer_ids,
            version,
        } => {
            {
                let mut sessions = state.agents.sessions.lock().expect("sessions lock");
                if let Some(session) = sessions.get_mut(agent_id)
                    && session.conn_id == conn_id
                {
                    session.selection_configured = display_selection.is_configured();
                    session.selection_state = display_selection;
                    if !deleted_printer_ids.is_empty() {
                        let deleted_set: HashSet<&str> =
                            deleted_printer_ids.iter().map(String::as_str).collect();
                        for pid in &deleted_printer_ids {
                            session.known_printer_channels.remove(pid);
                            session.printer_to_channels.remove(pid);
                        }
                        session
                            .channel_to_printer
                            .retain(|_, pid| !deleted_set.contains(pid.as_str()));
                    }
                }
            }
            if !acked_ids.is_empty() {
                state.agents.send_notification(
                    agent_id,
                    conn_id,
                    MessageBody::PlatformCancellationAck(PlatformCancellationAck {
                        cancellation_ids: acked_ids,
                        selection_version: version,
                    }),
                );
            }
        }
    }
}
