//! Local persistence and runtime filtering of user-selected devices (`{state_dir}/selected_devices.json`).
//!
//! Policy:
//! - Only devices explicitly selected during `lp-agent setup` are reported to the management
//!   platform or permitted to handle platform requests.
//! - If no selection record exists or no devices are selected, the agent reports 0 devices and logs
//!   a one-line hint to run `lp-agent setup`.
//! - Selected devices stay selected while unplugged or powered off and automatically resume
//!   reporting when they reconnect.

#[path = "selection_entry.rs"]
mod entry;
#[path = "selection_io.rs"]
mod io;
#[path = "selection_lock.rs"]
mod lock;
#[path = "selection_ops.rs"]
mod ops;

pub use entry::{SelectedDeviceEntry, SelectedDeviceIdentity};
pub(crate) use entry::{WifiAnchorView, check_wifi_anchors_compatible};
pub(crate) use io::{backup_corrupt_selection_bytes, write_selection_file};
pub use lock::{SELECTED_DEVICES_LOCK_FILE, STATE_MUTATION_LOCK_FILE};

use self::io::{
    merge_pending_cancellations, normalize_cancellations, normalize_entries, parse_selection_bytes,
    read_and_parse_verified_selection,
};
pub(crate) use self::lock::StateMutationLock;
use crate::{agent_info, agent_warn, service::private_acl};
use anyhow::{Context, Result, bail};
use lp_agent_proto::{
    AgentSelectionState, ReportedDevice, SelectedDeviceRef, SelectionCancellation, TransportKind,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Relative filename under `state_dir` storing the selected devices.
pub const SELECTED_DEVICES_FILE: &str = "selected_devices.json";

pub(super) const SELECTION_SCHEMA_VERSION: u32 = 1;

/// On-disk JSON document `{state_dir}/selected_devices.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedDevicesFile {
    pub version: u32,
    #[serde(default)]
    pub revision: u64,
    pub devices: Vec<SelectedDeviceEntry>,
    /// Explicit cancellation records produced ONLY by deliberate user deselection in
    /// `lp-agent setup`, persisted until acknowledged by the platform.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_cancellations: Vec<SelectionCancellation>,
}

impl Default for SelectedDevicesFile {
    fn default() -> Self {
        Self {
            version: SELECTION_SCHEMA_VERSION,
            revision: 0,
            devices: Vec::new(),
            pending_cancellations: Vec::new(),
        }
    }
}

/// Computes the next strictly monotonic on-disk selection version.
///
/// Anchored to UNIX microseconds (floor `1`) so recreating `selected_devices.json` after deletion
/// or corrupt-file recovery still produces a version strictly greater than earlier snapshots
/// persisted on the platform, while rapid consecutive commits within the same microsecond remain
/// strictly increasing via `prev.saturating_add(1)`.
pub(crate) fn next_selection_version(prev: u64) -> u64 {
    let now_us = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(1)
        .max(1);
    prev.saturating_add(1).max(now_us)
}

pub(super) fn entry_to_ref(entry: &SelectedDeviceEntry) -> SelectedDeviceRef {
    SelectedDeviceRef {
        transport: entry.transport,
        device_key: entry.device_key.clone(),
        adapter: entry.identity.adapter.clone(),
        model: entry.identity.model.clone().or_else(|| entry.model.clone()),
        serial: entry.identity.serial.clone(),
    }
}

/// Normalizes a `(transport, device_key)` pair for matching and deduplication.
pub fn canonical_selection_key(transport: TransportKind, device_key: &str) -> String {
    let trimmed = device_key.trim();
    match transport {
        TransportKind::Usb => trimmed.to_owned(),
        TransportKind::BtClassic | TransportKind::Ble | TransportKind::WifiDirect => {
            trimmed.to_ascii_lowercase()
        }
    }
}

/// Whether the local selection store reflects an explicit verified selection on disk or an
/// unknown state (missing file, corrupt file, or permission rejection).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum SelectionKnowledge {
    /// Verified selection file on disk (or explicit in-memory fixture). An empty entry list means
    /// the operator explicitly confirmed zero selected devices.
    Known,
    /// Selection file is absent or unreadable. Local filtering still permits zero devices, while
    /// the platform receives [`AgentSelectionState::Unknown`] and deletes nothing.
    #[default]
    Unknown,
}

#[derive(Default)]
struct SelectionInner {
    entries: Vec<SelectedDeviceEntry>,
    pending_cancellations: Vec<SelectionCancellation>,
    revision: u64,
    knowledge: SelectionKnowledge,
    /// True when `open_for_setup` observed a corrupt-but-validly-permissioned file that remains
    /// untouched on disk until a new selection is committed.
    corrupt_on_disk: bool,
    empty_logged: bool,
    logged_unselected: HashSet<(TransportKind, String)>,
}

impl SelectionInner {
    fn contains(&self, transport: TransportKind, device_key: &str) -> bool {
        let wanted = canonical_selection_key(transport, device_key);
        if wanted.is_empty() {
            return false;
        }
        self.entries.iter().any(|entry| {
            entry.transport == transport
                && canonical_selection_key(entry.transport, &entry.device_key) == wanted
        })
    }
}

/// Thread-safe store for selected devices loaded from `{state_dir}/selected_devices.json`.
pub struct SelectedDevicesStore {
    path: Option<PathBuf>,
    state: Mutex<SelectionInner>,
}

impl SelectedDevicesStore {
    /// Opens `{state_dir}/selected_devices.json`.
    ///
    /// A missing file opens with `knowledge = Unknown` so losing `selected_devices.json` while
    /// keeping `credentials.json` never causes the platform to delete registered printers.
    /// Always verifies directory & file permissions/ACL/ownership before reading an existing file.
    pub fn open(state_dir: &Path) -> Result<Self> {
        let _ = crate::state_commit::recover_pending_commit(state_dir)?;
        let path = state_dir.join(SELECTED_DEVICES_FILE);
        let (entries, pending_cancellations, revision, knowledge) =
            if fs::symlink_metadata(&path).is_ok() {
                let parsed = read_and_parse_verified_selection(&path)?;
                (
                    normalize_entries(parsed.devices),
                    normalize_cancellations(parsed.pending_cancellations),
                    parsed.revision,
                    SelectionKnowledge::Known,
                )
            } else {
                (Vec::new(), Vec::new(), 0, SelectionKnowledge::Unknown)
            };
        Ok(Self {
            path: Some(path),
            state: Mutex::new(SelectionInner {
                entries,
                pending_cancellations,
                revision,
                knowledge,
                corrupt_on_disk: false,
                empty_logged: false,
                logged_unselected: HashSet::new(),
            }),
        })
    }

    /// Opens `{state_dir}/selected_devices.json` for `lp-agent setup`.
    ///
    /// - Security/permission/symlink violations fail closed immediately.
    /// - Corrupt JSON or unsupported schema version (with valid permissions) is left untouched on
    ///   disk and reported as `Unknown` (`corrupt_detected = true`) until a new selection is
    ///   actually committed, preventing early quarantine from turning a cancelled setup into a
    ///   missing-file state.
    pub fn open_for_setup(state_dir: &Path) -> Result<(Self, bool)> {
        let _ = crate::state_commit::recover_pending_commit(state_dir)?;
        let path = state_dir.join(SELECTED_DEVICES_FILE);
        if fs::symlink_metadata(&path).is_err() {
            return Ok((
                Self {
                    path: Some(path),
                    state: Mutex::new(SelectionInner::default()),
                },
                false,
            ));
        }

        // Security check + handle read in one step: never quarantine or overwrite an insecure/symlinked file.
        let raw = private_acl::read_verified_private_file(&path)?;
        match parse_selection_bytes(&raw) {
            Ok(parsed) => Ok((
                Self {
                    path: Some(path),
                    state: Mutex::new(SelectionInner {
                        entries: normalize_entries(parsed.devices),
                        pending_cancellations: normalize_cancellations(
                            parsed.pending_cancellations,
                        ),
                        revision: parsed.revision,
                        knowledge: SelectionKnowledge::Known,
                        corrupt_on_disk: false,
                        empty_logged: false,
                        logged_unselected: HashSet::new(),
                    }),
                },
                false,
            )),
            Err(err) => {
                agent_warn!(
                    "selection",
                    "设备选择文件损坏，将在提交新选择时备份并替换 path={} reason={err}",
                    path.display()
                );
                Ok((
                    Self {
                        path: Some(path),
                        state: Mutex::new(SelectionInner {
                            knowledge: SelectionKnowledge::Unknown,
                            corrupt_on_disk: true,
                            ..SelectionInner::default()
                        }),
                    },
                    true,
                ))
            }
        }
    }

    /// Opens `{state_dir}/selected_devices.json`, falling back to an empty local filter with
    /// `knowledge = Unknown` if the file is absent, corrupt, or fails security verification so the
    /// agent reports zero devices while the platform deletes nothing.
    pub fn open_or_empty(state_dir: &Path) -> Self {
        match Self::open(state_dir) {
            Ok(store) => store,
            Err(err) => {
                agent_warn!(
                    "selection",
                    "读取设备选择文件失败，暂不上报任何设备，请重新运行 lp-agent setup reason={err}"
                );
                Self {
                    path: Some(state_dir.join(SELECTED_DEVICES_FILE)),
                    state: Mutex::new(SelectionInner {
                        knowledge: SelectionKnowledge::Unknown,
                        ..SelectionInner::default()
                    }),
                }
            }
        }
    }

    /// Creates an in-memory selection store with explicit `Known` state for unit/integration tests.
    pub fn in_memory(entries: Vec<SelectedDeviceEntry>) -> Self {
        Self {
            path: None,
            state: Mutex::new(SelectionInner {
                entries: normalize_entries(entries),
                pending_cancellations: Vec::new(),
                revision: 1,
                knowledge: SelectionKnowledge::Known,
                corrupt_on_disk: false,
                empty_logged: false,
                logged_unselected: HashSet::new(),
            }),
        }
    }

    /// Returns `true` when the backing selection file is absent, corrupt, or failed verification,
    /// signaling that the platform must NOT delete existing printers on reconcile.
    pub fn is_selection_unknown(&self) -> bool {
        self.state
            .lock()
            .expect("selection store lock poisoned")
            .knowledge
            == SelectionKnowledge::Unknown
    }

    /// Builds the explicit three-state protocol selection by loading the authoritative on-disk
    /// snapshot under [`StateMutationLock`] (when file-backed).
    pub fn to_protocol_state(&self) -> AgentSelectionState {
        self.load_authoritative_snapshot().selection
    }

    /// Returns the on-disk path when backed by `state_dir`.
    pub fn file_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Returns `true` when at least one device is currently selected.
    pub fn has_selected_devices(&self) -> bool {
        !self
            .state
            .lock()
            .expect("selection store lock poisoned")
            .entries
            .is_empty()
    }

    /// Returns `true` when at least one selected device uses `transport`.
    pub fn has_selected_transport(&self, transport: TransportKind) -> bool {
        self.state
            .lock()
            .expect("selection store lock poisoned")
            .entries
            .iter()
            .any(|e| e.transport == transport)
    }

    /// Returns `true` when `(transport, device_key)` is in the selected device list.
    pub fn is_selected(&self, transport: TransportKind, device_key: &str) -> bool {
        self.state
            .lock()
            .expect("selection store lock poisoned")
            .contains(transport, device_key)
    }

    /// Checks whether `dev` is selected AND consistent with persisted identity anchors.
    /// Returns `Ok(())` when allowed, `Err(false)` when unselected, or `Err(true)` when selected
    /// by key but rejected due to an identity conflict.
    pub fn check_reported_device(&self, dev: &ReportedDevice) -> std::result::Result<(), bool> {
        let wanted = canonical_selection_key(dev.transport, &dev.device_key);
        if wanted.is_empty() {
            return Err(false);
        }
        let guard = self.state.lock().expect("selection store lock poisoned");
        let Some(entry) = guard.entries.iter().find(|e| {
            e.transport == dev.transport
                && canonical_selection_key(e.transport, &e.device_key) == wanted
        }) else {
            return Err(false);
        };
        if entry.matches_reported(dev) {
            Ok(())
        } else {
            Err(true)
        }
    }

    /// Returns the persisted selection entry matching `(transport, device_key)`, if selected.
    pub fn entry_for(
        &self,
        transport: TransportKind,
        device_key: &str,
    ) -> Option<SelectedDeviceEntry> {
        let wanted = canonical_selection_key(transport, device_key);
        if wanted.is_empty() {
            return None;
        }
        self.state
            .lock()
            .expect("selection store lock poisoned")
            .entries
            .iter()
            .find(|e| {
                e.transport == transport
                    && canonical_selection_key(e.transport, &e.device_key) == wanted
            })
            .cloned()
    }

    /// Returns a snapshot of all selected device entries.
    pub fn entries(&self) -> Vec<SelectedDeviceEntry> {
        self.state
            .lock()
            .expect("selection store lock poisoned")
            .entries
            .clone()
    }

    /// Replaces the selected device list under a cross-process exclusive lock and optimistic
    /// revision check, refusing to overwrite a newer revision written concurrently by another
    /// process. Never fabricates explicit cancellation records (those may only be issued by
    /// `lp-agent setup` via [`crate::cli::setup::ExplicitCancellationBatch`]).
    ///
    /// When replacing a previously observed corrupt selection file, copies the corrupt bytes into
    /// a `0600` `.corrupt.<ts>` backup first and atomically overwrites `selected_devices.json` so
    /// the original corrupt file never disappears prior to a committed replacement.
    pub fn replace_all(&self, entries: Vec<SelectedDeviceEntry>) -> Result<()> {
        let normalized = normalize_entries(entries);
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
        let (next_rev, next_pending) = if let Some(path) = &self.path {
            let (next, existing_pending) = if guard.corrupt_on_disk {
                if fs::symlink_metadata(path).is_ok() {
                    let raw = private_acl::read_verified_private_file(path)?;
                    if parse_selection_bytes(&raw).is_ok() {
                        bail!("设备选择文件已被其他进程修复更新，请重试");
                    }
                    let backup = backup_corrupt_selection_bytes(path, &raw)?;
                    agent_warn!(
                        "selection",
                        "提交新选择前已备份损坏的选择文件 backup={}",
                        backup.display()
                    );
                }
                (next_selection_version(0), Vec::new())
            } else {
                let (disk_rev, disk_pending) = if fs::symlink_metadata(path).is_ok() {
                    let disk = read_and_parse_verified_selection(path)?;
                    (disk.revision, disk.pending_cancellations)
                } else {
                    (0, Vec::new())
                };
                if disk_rev != guard.revision {
                    bail!(
                        "设备选择文件已被其他进程更新（期望版本 {}，当前版本 {}），请重试",
                        guard.revision,
                        disk_rev
                    );
                }
                (next_selection_version(guard.revision), disk_pending)
            };
            let merged_pending =
                merge_pending_cancellations(existing_pending, Vec::new(), &normalized);
            let doc = SelectedDevicesFile {
                version: SELECTION_SCHEMA_VERSION,
                revision: next,
                devices: normalized.clone(),
                pending_cancellations: merged_pending.clone(),
            };
            write_selection_file(path, &doc)?;
            (next, merged_pending)
        } else {
            let merged_pending = merge_pending_cancellations(
                guard.pending_cancellations.clone(),
                Vec::new(),
                &normalized,
            );
            (next_selection_version(guard.revision), merged_pending)
        };
        guard.entries = normalized;
        guard.pending_cancellations = next_pending;
        guard.revision = next_rev;
        guard.knowledge = SelectionKnowledge::Known;
        guard.corrupt_on_disk = false;
        guard.empty_logged = false;
        guard.logged_unselected.clear();
        Ok(())
    }

    /// Validates revision/corrupt state and builds the target `SelectedDevicesFile` in memory
    /// while the caller already holds [`StateMutationLock`], without modifying disk yet.
    ///
    /// Explicit cancellation records can ONLY enter `pending_cancellations` via an
    /// [`crate::cli::setup::ExplicitCancellationBatch`] issued by `lp-agent setup`.
    pub(crate) fn prepare_commit_under_lock(
        &self,
        state_dir: &Path,
        entries: Vec<SelectedDeviceEntry>,
        explicit_cancellations: crate::cli::setup::ExplicitCancellationBatch,
        _lock: &StateMutationLock,
    ) -> Result<PreparedSelectionCommit> {
        let normalized = normalize_entries(entries);
        let guard = self.state.lock().expect("selection store lock poisoned");
        let path = self
            .path
            .clone()
            .unwrap_or_else(|| state_dir.join(SELECTED_DEVICES_FILE));
        let (next_rev, existing_pending, corrupt_raw_bytes) = if guard.corrupt_on_disk {
            let raw_opt = if fs::symlink_metadata(&path).is_ok() {
                let raw = private_acl::read_verified_private_file(&path)?;
                if parse_selection_bytes(&raw).is_ok() {
                    bail!("设备选择文件已被其他进程修复更新，请重试");
                }
                Some(raw)
            } else {
                None
            };
            (next_selection_version(0), Vec::new(), raw_opt)
        } else {
            let (disk_rev, disk_pending) = if fs::symlink_metadata(&path).is_ok() {
                let disk = read_and_parse_verified_selection(&path)?;
                (disk.revision, disk.pending_cancellations)
            } else {
                (0, Vec::new())
            };
            if disk_rev != guard.revision {
                bail!(
                    "设备选择文件已被其他进程更新（期望版本 {}，当前版本 {}），请重试",
                    guard.revision,
                    disk_rev
                );
            }
            (next_selection_version(guard.revision), disk_pending, None)
        };
        let mut stamped_cancellations = explicit_cancellations.into_records();
        for rec in &mut stamped_cancellations {
            rec.selection_version = next_rev;
        }
        let pending_cancellations =
            merge_pending_cancellations(existing_pending, stamped_cancellations, &normalized);
        Ok(PreparedSelectionCommit {
            doc: SelectedDevicesFile {
                version: SELECTION_SCHEMA_VERSION,
                revision: next_rev,
                devices: normalized,
                pending_cancellations,
            },
            corrupt_raw_bytes,
        })
    }

    /// Updates in-memory state after an atomic dual-file commit has succeeded on disk.
    pub(crate) fn apply_committed_snapshot(&self, doc: SelectedDevicesFile) {
        let mut guard = self.state.lock().expect("selection store lock poisoned");
        guard.entries = normalize_entries(doc.devices);
        guard.pending_cancellations = normalize_cancellations(doc.pending_cancellations);
        guard.revision = doc.revision;
        guard.knowledge = SelectionKnowledge::Known;
        guard.corrupt_on_disk = false;
        guard.empty_logged = false;
        guard.logged_unselected.clear();
    }

    /// Logs a single-line hint once when no devices are selected.
    pub fn log_empty_selection_once(&self) {
        let mut guard = self.state.lock().expect("selection store lock poisoned");
        if !guard.empty_logged {
            guard.empty_logged = true;
            agent_warn!(
                "selection",
                "尚未选择要上报的设备，暂不上报任何设备，请运行 lp-agent setup"
            );
        }
    }

    /// Logs once per discovered unselected device so the operator knows how to add it.
    pub fn log_unselected_discovered_once(&self, transport: TransportKind, device_key: &str) {
        let canon = canonical_selection_key(transport, device_key);
        if canon.is_empty() {
            return;
        }
        let mut guard = self.state.lock().expect("selection store lock poisoned");
        if guard.logged_unselected.insert((transport, canon)) {
            agent_info!(
                "selection",
                "发现未选中的设备，暂不上报，可运行 lp-agent setup 添加 transport={transport} device={device_key}"
            );
        }
    }

    /// Logs every rejected platform request targeting an unselected device.
    pub fn log_rejected_request(op: &str, transport: TransportKind, device_key: &str) {
        agent_warn!(
            "selection",
            "拒绝未选中设备的平台请求 op={op} transport={transport} device={device_key}"
        );
    }
}

/// In-memory prepared snapshot for atomic dual-file setup commit (`state_commit.rs`).
pub(crate) struct PreparedSelectionCommit {
    pub(crate) doc: SelectedDevicesFile,
    pub(crate) corrupt_raw_bytes: Option<Vec<u8>>,
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
