//! Locked mutation and runtime synchronization helpers for [`SelectedDevicesStore`]:
//! explicit cancellation acknowledgement, Editor Lite USB key transition, and identity-write
//! snapshot loading.

use super::{
    SELECTION_SCHEMA_VERSION, SelectedDeviceEntry, SelectedDevicesFile, SelectedDevicesStore,
    SelectionKnowledge, StateMutationLock, canonical_selection_key, entry_to_ref,
    io::{
        merge_pending_cancellations, normalize_cancellations, normalize_entries,
        read_and_parse_verified_selection, write_selection_file,
    },
    next_selection_version,
};
use crate::agent_warn;
use anyhow::{Context, Result};
use lp_agent_proto::{
    AgentSelectionSnapshot, AgentSelectionState, ReportedDevice, SelectionCancellation,
    TransportKind,
};
use std::{collections::HashSet, fs};

impl SelectedDevicesStore {
    /// Atomically reads the authoritative on-disk selection snapshot under [`StateMutationLock`],
    /// replays any pending WAL commit, refreshes this store's in-memory cache from disk, and
    /// returns a single versioned [`AgentSelectionSnapshot`] for `agent.selection_snapshot`.
    ///
    /// Guarantees that running or reconnecting instances NEVER serve stale in-memory selections
    /// or already-cleared cancellations after another process updates `selected_devices.json`.
    /// Missing, unreadable, or corrupt files fail closed to `selection_version = 0` + `Unknown`.
    pub fn load_authoritative_snapshot(&self) -> AgentSelectionSnapshot {
        // Lock order: StateMutationLock (1) -> SelectedDevicesStore::state (2).
        if let Some(path) = &self.path {
            let lock_ok = path.parent().and_then(|parent| {
                let lock = StateMutationLock::acquire(parent).ok()?;
                crate::state_commit::recover_pending_commit_locked(parent, &lock).ok()?;
                Some(lock)
            });
            let Some(_lock) = lock_ok else {
                let mut guard = self.state.lock().expect("selection store lock poisoned");
                guard.entries.clear();
                guard.pending_cancellations.clear();
                guard.revision = 0;
                guard.knowledge = SelectionKnowledge::Unknown;
                return AgentSelectionSnapshot::default();
            };

            let mut guard = self.state.lock().expect("selection store lock poisoned");
            if fs::symlink_metadata(path).is_err() {
                guard.entries.clear();
                guard.pending_cancellations.clear();
                guard.revision = 0;
                guard.knowledge = SelectionKnowledge::Unknown;
                guard.corrupt_on_disk = false;
                return AgentSelectionSnapshot::default();
            }
            let disk = match read_and_parse_verified_selection(path) {
                Ok(doc) => doc,
                Err(_) => {
                    guard.entries.clear();
                    guard.pending_cancellations.clear();
                    guard.revision = 0;
                    guard.knowledge = SelectionKnowledge::Unknown;
                    return AgentSelectionSnapshot::default();
                }
            };
            let normalized_entries = normalize_entries(disk.devices);
            let normalized_pending = normalize_cancellations(disk.pending_cancellations);
            if guard.entries != normalized_entries {
                guard.empty_logged = false;
                guard.logged_unselected.clear();
            }
            let refs = normalized_entries.iter().map(entry_to_ref).collect();
            let effective_rev = disk.revision.max(1);
            guard.entries = normalized_entries;
            guard.pending_cancellations = normalized_pending.clone();
            guard.revision = disk.revision;
            guard.knowledge = SelectionKnowledge::Known;
            guard.corrupt_on_disk = false;
            return AgentSelectionSnapshot {
                selection_version: effective_rev,
                selection: AgentSelectionState::from_selected(refs),
                pending_cancellations: normalized_pending,
            };
        }

        let guard = self.state.lock().expect("selection store lock poisoned");
        if guard.knowledge == SelectionKnowledge::Unknown {
            return AgentSelectionSnapshot::default();
        }
        AgentSelectionSnapshot {
            selection_version: guard.revision.max(1),
            selection: AgentSelectionState::from_selected(
                guard.entries.iter().map(entry_to_ref).collect(),
            ),
            pending_cancellations: guard.pending_cancellations.clone(),
        }
    }

    /// Returns all explicit cancellation records not yet acknowledged by the platform, loaded from
    /// the authoritative on-disk snapshot when file-backed.
    pub fn pending_cancellations(&self) -> Vec<SelectionCancellation> {
        self.load_authoritative_snapshot().pending_cancellations
    }

    /// Removes explicit cancellation records whose IDs have been durably acknowledged by the
    /// platform (`platform.cancellation_ack`).
    ///
    /// Runs under [`StateMutationLock`], replays any pending WAL commit, and re-reads disk first.
    /// Never recreates a missing or corrupt `selected_devices.json` file from stale memory; if
    /// the file is absent or unreadable, resets in-memory knowledge to `Unknown` and returns
    /// `Ok(false)`.
    pub fn acknowledge_cancellations(&self, acked_ids: &[String]) -> Result<bool> {
        let acked: HashSet<&str> = acked_ids
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if acked.is_empty() {
            return Ok(false);
        }

        // Lock order: StateMutationLock (1) -> SelectedDevicesStore::state (2).
        let _lock = if let Some(path) = &self.path {
            let parent = path.parent().context("设备选择文件路径无效")?;
            let lock = StateMutationLock::acquire(parent)?;
            let _ = crate::state_commit::recover_pending_commit_locked(parent, &lock)?;
            Some(lock)
        } else {
            None
        };

        let mut guard = self.state.lock().expect("selection store lock poisoned");
        if let Some(path) = &self.path {
            if fs::symlink_metadata(path).is_err() {
                guard.entries.clear();
                guard.pending_cancellations.clear();
                guard.revision = 0;
                guard.knowledge = SelectionKnowledge::Unknown;
                guard.corrupt_on_disk = false;
                return Ok(false);
            }
            let disk = match read_and_parse_verified_selection(path) {
                Ok(doc) => doc,
                Err(_) => {
                    guard.entries.clear();
                    guard.pending_cancellations.clear();
                    guard.revision = 0;
                    guard.knowledge = SelectionKnowledge::Unknown;
                    return Ok(false);
                }
            };
            let normalized_entries = normalize_entries(disk.devices);
            let existing_pending = normalize_cancellations(disk.pending_cancellations);
            let remaining: Vec<SelectionCancellation> = existing_pending
                .iter()
                .filter(|c| !acked.contains(c.id.trim()))
                .cloned()
                .collect();
            if remaining.len() == existing_pending.len() {
                guard.entries = normalized_entries;
                guard.pending_cancellations = existing_pending;
                guard.revision = disk.revision;
                guard.knowledge = SelectionKnowledge::Known;
                guard.corrupt_on_disk = false;
                return Ok(false);
            }
            let next_rev = next_selection_version(disk.revision);
            let next_doc = SelectedDevicesFile {
                version: SELECTION_SCHEMA_VERSION,
                revision: next_rev,
                devices: normalized_entries.clone(),
                pending_cancellations: remaining.clone(),
            };
            write_selection_file(path, &next_doc)?;
            guard.entries = normalized_entries;
            guard.pending_cancellations = remaining;
            guard.revision = next_rev;
            guard.knowledge = SelectionKnowledge::Known;
            guard.corrupt_on_disk = false;
            return Ok(true);
        }

        let before = guard.pending_cancellations.len();
        guard
            .pending_cancellations
            .retain(|c| !acked.contains(c.id.trim()));
        if guard.pending_cancellations.len() != before {
            guard.revision = next_selection_version(guard.revision);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Replaces `old_key` with `new_key` after a verified Brother Editor Lite mode transition.
    ///
    /// Runs under a cross-process exclusive lock and re-reads the latest on-disk selection first
    /// so a deselected printer is never revived and the obsolete Editor Lite drive key is removed.
    pub fn record_key_transition(&self, transport: TransportKind, old_key: &str, new_key: &str) {
        self.record_key_transition_with_device(transport, old_key, new_key, None);
    }

    /// Replaces `old_key` with `new_key` after a verified Brother Editor Lite mode transition,
    /// refreshing persisted identity anchors from `new_dev` when available.
    pub fn record_key_transition_with_device(
        &self,
        transport: TransportKind,
        old_key: &str,
        new_key: &str,
        new_dev: Option<&ReportedDevice>,
    ) {
        let new_trimmed = new_key.trim();
        if new_trimmed.is_empty() {
            return;
        }
        // Lock order: StateMutationLock (1) -> SelectedDevicesStore::state (2).
        let _lock = if let Some(path) = &self.path {
            let Some(parent) = path.parent() else {
                return;
            };
            match StateMutationLock::acquire(parent) {
                Ok(lock) => {
                    if let Err(err) =
                        crate::state_commit::recover_pending_commit_locked(parent, &lock)
                    {
                        agent_warn!(
                            "selection",
                            "精简模式切换前恢复未完成的配置提交失败，放弃更新 reason={err}"
                        );
                        return;
                    }
                    Some(lock)
                }
                Err(err) => {
                    agent_warn!(
                        "selection",
                        "获取设备选择文件锁失败，放弃更新精简模式设备键 reason={err}"
                    );
                    return;
                }
            }
        } else {
            None
        };

        let mut guard = self.state.lock().expect("selection store lock poisoned");
        if let Some(path) = &self.path {
            if fs::symlink_metadata(path).is_ok() {
                match read_and_parse_verified_selection(path) {
                    Ok(disk) => {
                        guard.entries = normalize_entries(disk.devices);
                        guard.pending_cancellations =
                            normalize_cancellations(disk.pending_cancellations);
                        guard.revision = disk.revision;
                        guard.knowledge = SelectionKnowledge::Known;
                        guard.corrupt_on_disk = false;
                    }
                    Err(err) => {
                        agent_warn!(
                            "selection",
                            "精简模式切换前重读设备选择文件失败，放弃更新 reason={err}"
                        );
                        guard.entries.clear();
                        guard.pending_cancellations.clear();
                        guard.revision = 0;
                        guard.knowledge = SelectionKnowledge::Unknown;
                        return;
                    }
                }
            } else {
                guard.entries.clear();
                guard.pending_cancellations.clear();
                guard.revision = 0;
                guard.knowledge = SelectionKnowledge::Unknown;
                return;
            }
        } else if guard.knowledge == SelectionKnowledge::Unknown {
            return;
        }

        if !guard.contains(transport, old_key) {
            return;
        }
        let old_canon = canonical_selection_key(transport, old_key);
        let inherited = guard
            .entries
            .iter()
            .find(|e| {
                e.transport == transport
                    && canonical_selection_key(e.transport, &e.device_key) == old_canon
            })
            .cloned();
        let mut next: Vec<SelectedDeviceEntry> = guard
            .entries
            .iter()
            .filter(|e| {
                !(e.transport == transport
                    && canonical_selection_key(e.transport, &e.device_key) == old_canon)
            })
            .cloned()
            .collect();
        let replacement = if let Some(dev) = new_dev {
            let mut entry = SelectedDeviceEntry::from_reported(dev);
            entry.device_key = new_trimmed.to_owned();
            if entry.identity.serial.is_none() {
                entry.identity.serial = inherited.as_ref().and_then(|e| e.identity.serial.clone());
            }
            if entry.label.is_none() {
                entry.label = inherited.and_then(|e| e.label);
            }
            entry
        } else {
            let mut identity = inherited
                .as_ref()
                .map(|e| e.identity.clone())
                .unwrap_or_default();
            // Editor Lite transitions change USB PID (0x2000 -> printer PID), so clear stale PID.
            identity.pid = None;
            identity.editor_lite = false;
            SelectedDeviceEntry {
                transport,
                device_key: new_trimmed.to_owned(),
                model: inherited.as_ref().and_then(|e| e.model.clone()),
                label: inherited.and_then(|e| e.label),
                identity,
            }
        };
        next.push(replacement);
        let normalized = normalize_entries(next);
        let next_pending = merge_pending_cancellations(
            guard.pending_cancellations.clone(),
            Vec::new(),
            &normalized,
        );
        let next_rev = next_selection_version(guard.revision);
        let next_doc = SelectedDevicesFile {
            version: SELECTION_SCHEMA_VERSION,
            revision: next_rev,
            devices: normalized.clone(),
            pending_cancellations: next_pending.clone(),
        };
        if let Some(path) = &self.path
            && let Err(err) = write_selection_file(path, &next_doc)
        {
            agent_warn!(
                "selection",
                "保存精简模式切换后的新设备键失败 old={old_key} new={new_trimmed} reason={err}"
            );
            return;
        }
        guard.entries = normalized;
        guard.pending_cancellations = next_pending;
        guard.revision = next_rev;
    }

    /// Reloads the authoritative selection snapshot under `StateMutationLock` (when file-backed)
    /// for atomic identity commits. Never recreates a missing or unknown selection file from stale
    /// in-memory state; instead resets in-memory knowledge to `Unknown` and returns
    /// [`crate::state_commit::IdentityWriteError::SelectionUnavailable`].
    pub(crate) fn load_snapshot_for_identity_write(
        &self,
        _lock: Option<&StateMutationLock>,
    ) -> std::result::Result<SelectedDevicesFile, crate::state_commit::IdentityWriteError> {
        let mut guard = self.state.lock().expect("selection store lock poisoned");
        if let Some(path) = &self.path {
            if fs::symlink_metadata(path).is_err() {
                guard.entries.clear();
                guard.pending_cancellations.clear();
                guard.revision = 0;
                guard.knowledge = SelectionKnowledge::Unknown;
                guard.corrupt_on_disk = false;
                return Err(
                    crate::state_commit::IdentityWriteError::SelectionUnavailable(
                        "设备选择文件缺失，拒绝重建".into(),
                    ),
                );
            }
            let disk = read_and_parse_verified_selection(path).map_err(|err| {
                guard.entries.clear();
                guard.pending_cancellations.clear();
                guard.revision = 0;
                guard.knowledge = SelectionKnowledge::Unknown;
                crate::state_commit::IdentityWriteError::SelectionUnavailable(err.to_string())
            })?;
            let normalized = normalize_entries(disk.devices);
            let pending = normalize_cancellations(disk.pending_cancellations);
            guard.entries = normalized.clone();
            guard.pending_cancellations = pending.clone();
            guard.revision = disk.revision;
            guard.knowledge = SelectionKnowledge::Known;
            guard.corrupt_on_disk = false;
            return Ok(SelectedDevicesFile {
                version: SELECTION_SCHEMA_VERSION,
                revision: disk.revision,
                devices: normalized,
                pending_cancellations: pending,
            });
        }
        if guard.knowledge == SelectionKnowledge::Unknown {
            return Err(
                crate::state_commit::IdentityWriteError::SelectionUnavailable(
                    "设备选择状态未知".into(),
                ),
            );
        }
        Ok(SelectedDevicesFile {
            version: SELECTION_SCHEMA_VERSION,
            revision: guard.revision,
            devices: guard.entries.clone(),
            pending_cancellations: guard.pending_cancellations.clone(),
        })
    }
}
