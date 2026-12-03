//! Atomic dual-file setup commit, single authoritative verified-identity commit, and
//! crash-recovery write-ahead redo journal (`{state_dir}/.setup_commit_journal.json`).
//!
//! Structural invariants:
//! - Both `wifi_secrets.json` and `selected_devices.json` are committed under ONE exclusive
//!   [`StateMutationLock`].
//! - All secret payloads are encrypted/protected BEFORE writing the journal (zero plaintext in
//!   the journal file).
//! - Any crash BEFORE `.setup_commit_journal.json` is atomically renamed into place leaves BOTH
//!   target files untouched ("none applied").
//! - Any crash AFTER `.setup_commit_journal.json` is committed is idempotently replayed on the
//!   next open/mutation of either store until BOTH files reach the exact committed snapshot and
//!   the journal is removed ("all applied").
//! - [`commit_verified_wifi_identity`] is the SINGLE agent-side function for writing verified
//!   device identity (and optional passphrase) into both `selected_devices.json` and
//!   `wifi_secrets.json`: it verifies all existing anchors in both stores BEFORE mutating either
//!   file, refuses to recreate a missing/unknown selection file on disk, and commits both stores
//!   atomically in one WAL transaction.

#[path = "state_commit_identity.rs"]
mod identity;

use self::identity::apply_verified_wifi_identity_to_docs;
use crate::{
    agent_info, agent_warn,
    selection::{
        SELECTED_DEVICES_FILE, SelectedDeviceEntry, SelectedDevicesFile, SelectedDevicesStore,
        StateMutationLock, backup_corrupt_selection_bytes, write_selection_file,
    },
    service::private_acl,
    wifi::secrets::{
        PersistedSecretsFile, StagedWifiSecretUpdate, WIFI_SECRETS_FILE, WifiDeviceIdentity,
        WifiSecretStore,
    },
};
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::SecretPassphrase;
use serde::{Deserialize, Serialize};
use std::{fmt, fs, path::Path};

/// Write-ahead redo commit journal under `state_dir`.
pub const SETUP_COMMIT_JOURNAL_FILE: &str = ".setup_commit_journal.json";

const COMMIT_JOURNAL_VERSION: u32 = 1;

/// Parameters for [`commit_verified_wifi_identity`], the single authoritative agent-side identity
/// write entry point.
#[derive(Clone)]
pub struct VerifiedWifiIdentityWrite<'a> {
    pub device_key: &'a str,
    /// Raw SSID string preserved verbatim (including leading/trailing whitespace).
    pub ssid: &'a str,
    /// Optional passphrase to persist alongside identity metadata (e.g. `wifi.set_credential`).
    pub passphrase: Option<SecretPassphrase>,
    /// Newly observed or live-verified identity anchors to merge non-destructively.
    pub identity: WifiDeviceIdentity,
    /// When `true`, only updates `wifi_secrets.json` if an entry already exists for `device_key`
    /// (used for passive enrichment after probe in unfiltered standalone mode; in selection mode,
    /// a newly learned selection anchor still writes metadata so both stores remain aligned).
    pub update_secrets_only_if_present: bool,
    /// When `true` (live verification binding a previously unknown BSSID for the first time),
    /// requires a live `serial` value whenever a serial anchor is already recorded in either
    /// `selected_devices.json` or `wifi_secrets.json`.
    pub require_serial_proof_for_new_bssid: bool,
}

impl fmt::Debug for VerifiedWifiIdentityWrite<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedWifiIdentityWrite")
            .field("device_key", &self.device_key)
            .field("ssid", &self.ssid)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "[REDACTED]"),
            )
            .field("identity", &self.identity)
            .field(
                "update_secrets_only_if_present",
                &self.update_secrets_only_if_present,
            )
            .field(
                "require_serial_proof_for_new_bssid",
                &self.require_serial_proof_for_new_bssid,
            )
            .finish()
    }
}

/// Outcome returned by [`commit_verified_wifi_identity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedWifiIdentityCommit {
    pub selection_updated: bool,
    pub secrets_updated: bool,
}

/// Typed error returned by [`commit_verified_wifi_identity`]. When any error is returned, NEITHER
/// `selected_devices.json` NOR `wifi_secrets.json` is modified.
#[derive(Debug)]
pub enum IdentityWriteError {
    /// Incoming anchors contradict an existing anchor in `selected_devices.json` or
    /// `wifi_secrets.json` (or the two stores disagree).
    AnchorConflict(String),
    /// Selection file is missing, corrupt, or unknown on disk; refuses to recreate it from memory.
    SelectionUnavailable(String),
    /// Selection enforcement is active and `device_key` is not in the on-disk selected list.
    DeviceNotSelected(String),
    /// Input validation, ACL/security, lock, or I/O error.
    Io(anyhow::Error),
}

impl fmt::Display for IdentityWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AnchorConflict(msg)
            | Self::SelectionUnavailable(msg)
            | Self::DeviceNotSelected(msg) => f.write_str(msg),
            Self::Io(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for IdentityWriteError {}

impl From<anyhow::Error> for IdentityWriteError {
    fn from(err: anyhow::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum SecretsCommitOp {
    Write { doc: PersistedSecretsFile },
    DeleteIfEmpty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SetupCommitJournal {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secrets_op: Option<SecretsCommitOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_selection: Option<SelectedDevicesFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    corrupt_selection_backup_b64: Option<String>,
}

/// Recovers any pending setup commit journal under `state_dir` by acquiring [`StateMutationLock`].
/// Fast-paths without acquiring the lock when no journal file exists.
pub fn recover_pending_commit(state_dir: &Path) -> Result<bool> {
    let journal_path = state_dir.join(SETUP_COMMIT_JOURNAL_FILE);
    if fs::symlink_metadata(&journal_path).is_err() {
        return Ok(false);
    }
    let lock = StateMutationLock::acquire(state_dir)?;
    recover_pending_commit_locked(state_dir, &lock)
}

/// Idempotently replays any pending `.setup_commit_journal.json` while the caller already holds
/// [`StateMutationLock`].
pub(crate) fn recover_pending_commit_locked(
    state_dir: &Path,
    _lock: &StateMutationLock,
) -> Result<bool> {
    let journal_path = state_dir.join(SETUP_COMMIT_JOURNAL_FILE);
    if fs::symlink_metadata(&journal_path).is_err() {
        return Ok(false);
    }
    let raw = private_acl::read_verified_private_file(&journal_path)
        .context("读取未完成的配置提交日志失败")?;
    let journal: SetupCommitJournal =
        serde_json::from_slice(&raw).context("解析未完成的配置提交日志失败")?;
    ensure!(
        journal.version == COMMIT_JOURNAL_VERSION,
        "不支持的配置提交日志版本"
    );
    apply_journal_targets(state_dir, &journal)?;
    let _ = private_acl::remove_verified_private_file(&journal_path)?;
    agent_warn!(
        "setup",
        "已自动恢复上次中断的配置提交，凭据与设备选择已对齐"
    );
    Ok(true)
}

/// Single authoritative agent-side function for writing verified Wi-Fi Direct device identity
/// (and optional passphrase) into both `selected_devices.json` and `wifi_secrets.json`.
///
/// Structural guarantees:
/// 1. Acquires the per-directory [`StateMutationLock`] (when either store is file-backed),
///    replays any pending WAL commit, and re-reads both files from disk before validating.
/// 2. Refuses to recreate a missing/corrupt/unknown `selected_devices.json` from memory and
///    refuses to mutate `wifi_secrets.json` if selection is enforced and the device is not
///    selected on disk.
/// 3. Checks incoming identity anchors (`adapter`, `model`, `serial`, raw `ssid`, `bssid`)
///    against ALL existing anchors in both `selected_devices.json` and `wifi_secrets.json` BEFORE
///    mutating either store; on any conflict, returns [`IdentityWriteError::AnchorConflict`] with
///    NEITHER file modified.
/// 4. Commits both updated snapshots in a single redo-WAL transaction so crashes leave either
///    neither file updated or both files updated identically.
pub fn commit_verified_wifi_identity(
    selection: Option<&SelectedDevicesStore>,
    secrets: &WifiSecretStore,
    write: VerifiedWifiIdentityWrite<'_>,
) -> std::result::Result<VerifiedWifiIdentityCommit, IdentityWriteError> {
    commit_verified_wifi_identity_inner(selection, secrets, write, false)
}

fn commit_verified_wifi_identity_inner(
    selection: Option<&SelectedDevicesStore>,
    secrets: &WifiSecretStore,
    write: VerifiedWifiIdentityWrite<'_>,
    #[cfg_attr(not(test), allow(unused_variables))] simulate_crash_after_secrets: bool,
) -> std::result::Result<VerifiedWifiIdentityCommit, IdentityWriteError> {
    let key = write.device_key.trim();
    if key.is_empty() {
        return Err(IdentityWriteError::Io(anyhow!("设备标识不能为空")));
    }
    let ssid = write.ssid;
    if ssid.trim().is_empty() {
        return Err(IdentityWriteError::Io(anyhow!("网络名称不能为空")));
    }
    if ssid.bytes().any(|b| b.is_ascii_control()) {
        return Err(IdentityWriteError::Io(anyhow!("网络名称不能包含控制字符")));
    }
    secrets.ensure_writable()?;

    let sel_dir = selection.and_then(|s| s.file_path()).and_then(Path::parent);
    let sec_dir = secrets.file_path().and_then(Path::parent);
    if let (Some(a), Some(b)) = (sel_dir, sec_dir)
        && a != b
    {
        return Err(IdentityWriteError::Io(anyhow!(
            "选择文件与凭据文件不在同一状态目录"
        )));
    }
    let state_dir = sel_dir.or(sec_dir);

    let lock = if let Some(dir) = state_dir {
        private_acl::ensure_private_state_dir(dir)?;
        let lock = StateMutationLock::acquire(dir)?;
        let _ = recover_pending_commit_locked(dir, &lock)?;
        Some(lock)
    } else {
        None
    };

    let mut sel_doc = match selection {
        Some(sel_store) => Some(sel_store.load_snapshot_for_identity_write(lock.as_ref())?),
        None => None,
    };

    let mut sec_doc = secrets.snapshot_for_commit(lock.as_ref())?;
    let commit =
        apply_verified_wifi_identity_to_docs(sel_doc.as_mut(), &mut sec_doc, &write, true)?;
    let selection_updated = commit.selection_updated;
    let secrets_updated = commit.secrets_updated;

    if !selection_updated && !secrets_updated {
        return Ok(commit);
    }

    // 6. Persist atomically via the single WAL journal when file-backed.
    if let Some(dir) = state_dir {
        let secrets_op = (secrets_updated && secrets.file_path().is_some()).then(|| {
            if sec_doc.entries.is_empty() && sec_doc.devices.is_empty() {
                SecretsCommitOp::DeleteIfEmpty
            } else {
                SecretsCommitOp::Write {
                    doc: sec_doc.clone(),
                }
            }
        });
        let target_selection = (selection_updated
            && selection.and_then(|s| s.file_path()).is_some())
        .then(|| sel_doc.clone())
        .flatten();

        if secrets_op.is_some() || target_selection.is_some() {
            let journal = SetupCommitJournal {
                version: COMMIT_JOURNAL_VERSION,
                secrets_op,
                target_selection,
                corrupt_selection_backup_b64: None,
            };
            let journal_path = dir.join(SETUP_COMMIT_JOURNAL_FILE);
            let journal_bytes =
                serde_json::to_vec_pretty(&journal).context("序列化身份提交日志失败")?;
            private_acl::write_private_file_atomic(&journal_path, &journal_bytes)?;

            #[cfg(test)]
            if simulate_crash_after_secrets {
                apply_secrets_op(dir, journal.secrets_op.as_ref())?;
                return Err(IdentityWriteError::Io(anyhow!(
                    "simulated crash mid-identity-commit after writing secrets"
                )));
            }

            apply_journal_targets(dir, &journal)?;
            let _ = private_acl::remove_verified_private_file(&journal_path)?;
        }
    }

    // 7. Refresh in-memory stores to match the committed snapshots (lock order: selection -> secrets).
    if selection_updated && let (Some(sel_store), Some(doc)) = (selection, sel_doc) {
        sel_store.apply_committed_snapshot(doc);
    }
    if secrets_updated {
        secrets.apply_committed_snapshot(sec_doc);
    }

    Ok(commit)
}

/// Commits staged Wi-Fi Direct credential updates AND the updated selected-device list (alongside
/// any explicit cancellation records issued by `lp-agent setup`) atomically under a single
/// [`StateMutationLock`] with redo WAL crash recovery.
pub(crate) fn commit_setup_state(
    state_dir: &Path,
    prev_selection: &SelectedDevicesStore,
    next_entries: Option<Vec<SelectedDeviceEntry>>,
    explicit_cancellations: crate::cli::setup::ExplicitCancellationBatch,
    secrets_store: &WifiSecretStore,
    staged_wifi: &[StagedWifiSecretUpdate],
) -> Result<usize> {
    commit_setup_state_inner(
        state_dir,
        prev_selection,
        next_entries,
        explicit_cancellations,
        secrets_store,
        staged_wifi,
        false,
    )
}

fn commit_setup_state_inner(
    state_dir: &Path,
    prev_selection: &SelectedDevicesStore,
    next_entries: Option<Vec<SelectedDeviceEntry>>,
    explicit_cancellations: crate::cli::setup::ExplicitCancellationBatch,
    secrets_store: &WifiSecretStore,
    staged_wifi: &[StagedWifiSecretUpdate],
    #[cfg_attr(not(test), allow(unused_variables))] simulate_crash_after_secrets: bool,
) -> Result<usize> {
    if next_entries.is_none() && staged_wifi.is_empty() {
        return Ok(prev_selection.entries().len());
    }

    if !staged_wifi.is_empty() {
        secrets_store.ensure_writable()?;
    }
    private_acl::ensure_private_state_dir(state_dir)?;

    let lock = StateMutationLock::acquire(state_dir)?;
    let _ = recover_pending_commit_locked(state_dir, &lock)?;

    // 1. Prepare selection snapshot and route EVERY staged Wi-Fi identity update through the
    //    single unified `apply_verified_wifi_identity_to_docs` path so `selected_devices.json`
    //    and `wifi_secrets.json` always receive identical anchors in one atomic WAL transaction.
    let (mut sel_doc, corrupt_raw_bytes, mut selection_updated, mut revision_bumped) =
        if let Some(entries) = next_entries {
            let prepared_sel = prev_selection.prepare_commit_under_lock(
                state_dir,
                entries,
                explicit_cancellations,
                &lock,
            )?;
            (
                Some(prepared_sel.doc),
                prepared_sel.corrupt_raw_bytes,
                true,
                true,
            )
        } else {
            let loaded = prev_selection
                .load_snapshot_for_identity_write(Some(&lock))
                .ok();
            (loaded, None, false, false)
        };

    let mut prepared_secrets = if !staged_wifi.is_empty() {
        Some(secrets_store.snapshot_for_commit(Some(&lock))?)
    } else {
        None
    };
    let mut secrets_updated = false;

    if let Some(ref mut sec_doc) = prepared_secrets {
        for update in staged_wifi {
            let write = match update {
                StagedWifiSecretUpdate::SetCredential {
                    device_key,
                    ssid,
                    passphrase,
                    identity,
                } => VerifiedWifiIdentityWrite {
                    device_key,
                    ssid,
                    passphrase: Some(passphrase.clone()),
                    identity: identity.clone(),
                    update_secrets_only_if_present: false,
                    require_serial_proof_for_new_bssid: true,
                },
                StagedWifiSecretUpdate::UpsertIdentity {
                    device_key,
                    ssid,
                    identity,
                } => VerifiedWifiIdentityWrite {
                    device_key,
                    ssid,
                    passphrase: None,
                    identity: identity.clone(),
                    update_secrets_only_if_present: false,
                    require_serial_proof_for_new_bssid: true,
                },
            };
            let step = apply_verified_wifi_identity_to_docs(
                sel_doc.as_mut(),
                sec_doc,
                &write,
                !revision_bumped,
            )
            .map_err(|err| anyhow!("{err}"))?;
            if step.selection_updated {
                selection_updated = true;
                revision_bumped = true;
            }
            if step.secrets_updated {
                secrets_updated = true;
            }
        }
    }

    if !selection_updated && !secrets_updated {
        return Ok(sel_doc
            .as_ref()
            .map(|d| d.devices.len())
            .unwrap_or_else(|| prev_selection.entries().len()));
    }

    let secrets_op = if secrets_updated {
        prepared_secrets.as_ref().map(|doc| {
            if doc.entries.is_empty() && doc.devices.is_empty() {
                SecretsCommitOp::DeleteIfEmpty
            } else {
                SecretsCommitOp::Write { doc: doc.clone() }
            }
        })
    } else {
        None
    };

    let journal = SetupCommitJournal {
        version: COMMIT_JOURNAL_VERSION,
        secrets_op,
        target_selection: selection_updated.then(|| sel_doc.clone()).flatten(),
        corrupt_selection_backup_b64: corrupt_raw_bytes.as_deref().map(|b| BASE64.encode(b)),
    };

    // 2. Atomic Commit Point: persist WAL journal (contains zero plaintext passphrases).
    let journal_path = state_dir.join(SETUP_COMMIT_JOURNAL_FILE);
    let journal_bytes = serde_json::to_vec_pretty(&journal).context("序列化配置提交日志失败")?;
    private_acl::write_private_file_atomic(&journal_path, &journal_bytes)?;

    #[cfg(test)]
    if simulate_crash_after_secrets {
        // Apply secrets ONLY and return without writing selection or deleting journal,
        // simulating a hard power loss / SIGKILL mid-commit.
        apply_secrets_op(state_dir, journal.secrets_op.as_ref())?;
        anyhow::bail!("simulated crash mid-commit after writing secrets");
    }

    // 3. Apply both targets idempotently, then remove the WAL journal.
    apply_journal_targets(state_dir, &journal)?;
    let _ = private_acl::remove_verified_private_file(&journal_path)?;

    // 4. Refresh in-memory stores to match the exact committed snapshots (lock order: selection -> secrets).
    let count = sel_doc
        .as_ref()
        .map(|d| d.devices.len())
        .unwrap_or_else(|| prev_selection.entries().len());
    if selection_updated && let Some(doc) = sel_doc {
        prev_selection.apply_committed_snapshot(doc);
    }
    if secrets_updated && let Some(doc) = prepared_secrets {
        secrets_store.apply_committed_snapshot(doc);
    }
    agent_info!("setup", "已原子提交设备选择与无线凭据 count={count}");
    Ok(count)
}

fn apply_journal_targets(state_dir: &Path, journal: &SetupCommitJournal) -> Result<()> {
    if let Some(ref b64) = journal.corrupt_selection_backup_b64
        && let Ok(raw) = BASE64.decode(b64.trim())
    {
        let sel_path = state_dir.join(SELECTED_DEVICES_FILE);
        // Only write a corrupt backup if the existing file is still corrupt (avoid duplicate
        // backups if replay runs after selection was already replaced).
        let existing_is_still_corrupt = fs::symlink_metadata(&sel_path).is_ok()
            && private_acl::read_verified_private_file(&sel_path)
                .ok()
                .is_none_or(|b| serde_json::from_slice::<SelectedDevicesFile>(&b).is_err());
        if existing_is_still_corrupt {
            let backup = backup_corrupt_selection_bytes(&sel_path, &raw)?;
            agent_warn!(
                "selection",
                "提交新选择前已备份损坏的选择文件 backup={}",
                backup.display()
            );
        }
    }
    apply_secrets_op(state_dir, journal.secrets_op.as_ref())?;
    if let Some(ref target_sel) = journal.target_selection {
        let sel_path = state_dir.join(SELECTED_DEVICES_FILE);
        write_selection_file(&sel_path, target_sel)?;
    }
    Ok(())
}

fn apply_secrets_op(state_dir: &Path, op: Option<&SecretsCommitOp>) -> Result<()> {
    let Some(op) = op else {
        return Ok(());
    };
    let secrets_path = state_dir.join(WIFI_SECRETS_FILE);
    match op {
        SecretsCommitOp::Write { doc } => {
            let bytes = serde_json::to_vec_pretty(doc).context("序列化无线直连凭据失败")?;
            private_acl::write_private_file_atomic(&secrets_path, &bytes)
        }
        SecretsCommitOp::DeleteIfEmpty => {
            let _ = private_acl::remove_verified_private_file(&secrets_path)?;
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "state_commit_tests.rs"]
mod tests;
