//! Local-only Wi-Fi Direct credential storage (`{state_dir}/wifi_secrets.json`), memory
//! zeroization, and single-attempt documented factory default password tracking.
//!
//! Security guarantees:
//! - Passphrases live exclusively on the agent host and are never returned to the platform.
//! - On Windows, passphrases are encrypted via Win32 DPAPI (`CryptProtectData` with
//!   `CRYPTPROTECT_UI_FORBIDDEN`) bound to the current service/user context before writing to disk.
//! - On Unix/Linux, `wifi_secrets.json` is written atomically with `0600` permissions inside a
//!   `0700` directory; loading rejects symlinks or group/other-readable files.
//! - Removing the last credential removes `wifi_secrets.json` from disk.
//! - Documented factory default passphrases are tried at most once per device; once authentication
//!   fails, the agent never guesses or retries defaults until an administrator sets a passphrase.

#[path = "secrets_auth.rs"]
mod auth;
#[path = "secrets_io.rs"]
mod io;

pub use self::auth::{
    PassphraseSource, WifiAuthTracker, compute_credential_state, resolve_passphrase,
};

use self::io::{
    ZeroizingBytes, protect_passphrase, quarantine_corrupt_secret_file,
    read_verified_private_secret_file, remove_verified_private_secret_file, unprotect_passphrase,
    write_private_secret_atomic, zero_bytes,
};
use crate::{agent_warn, selection::StateMutationLock, state_commit};
use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::{SecretPassphrase, WifiSecurityKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt, fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Relative filename under `state_dir` storing local Wi-Fi Direct credentials.
pub const WIFI_SECRETS_FILE: &str = "wifi_secrets.json";

const SECRETS_SCHEMA_VERSION: u32 = 2;
const MAX_PASSPHRASE_BYTES: usize = 64;

fn is_false(b: &bool) -> bool {
    !*b
}

/// Decrypted local credential entry returned by [`WifiSecretStore::get`].
#[derive(Clone, PartialEq, Eq)]
pub struct StoredWifiSecret {
    pub ssid: String,
    pub passphrase: SecretPassphrase,
    pub updated_at: i64,
}

impl fmt::Debug for StoredWifiSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredWifiSecret")
            .field("ssid", &self.ssid)
            .field("passphrase", &"[REDACTED]")
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Non-sensitive Wi-Fi Direct device identity persisted alongside credentials so custom SSIDs,
/// confirmed models, and hardware serial numbers survive agent restarts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiDeviceIdentity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_ssid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bssid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<WifiSecurityKind>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub confirmed: bool,
}

fn normalize_bssid_12hex(raw: &str) -> Option<String> {
    let hex: String = raw
        .bytes()
        .filter(|b| b.is_ascii_hexdigit())
        .map(|b| (b as char).to_ascii_lowercase())
        .collect();
    (hex.len() == 12).then_some(hex)
}

fn non_empty_trimmed(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

impl WifiDeviceIdentity {
    /// Verifies that `incoming` does not contradict any already-recorded identity anchor
    /// (`adapter`, `model`, `serial`, `bssid`) on `self`.
    pub fn ensure_compatible_with(&self, incoming: &Self) -> Result<()> {
        if let (Some(exp), Some(got)) = (
            non_empty_trimmed(self.adapter.as_deref()),
            non_empty_trimmed(incoming.adapter.as_deref()),
        ) && exp != got
        {
            bail!("设备身份与记录不符");
        }
        if let (Some(exp), Some(got)) = (
            non_empty_trimmed(self.model.as_deref()),
            non_empty_trimmed(incoming.model.as_deref()),
        ) && !exp.eq_ignore_ascii_case(got)
        {
            bail!("设备身份与记录不符");
        }
        if let (Some(exp), Some(got)) = (
            non_empty_trimmed(self.serial.as_deref()),
            non_empty_trimmed(incoming.serial.as_deref()),
        ) && !lp_agent_proto::serial_matches_loose(exp, got)
        {
            bail!("设备身份与记录不符");
        }
        if let (Some(exp), Some(got)) = (
            self.bssid.as_deref().and_then(normalize_bssid_12hex),
            incoming.bssid.as_deref().and_then(normalize_bssid_12hex),
        ) && exp != got
        {
            bail!("设备身份与记录不符");
        }
        Ok(())
    }

    pub(crate) fn merged_over(self, prev: &Self) -> Self {
        Self {
            adapter: prev.adapter.clone().or(self.adapter),
            model: prev.model.clone().or(self.model),
            serial: prev.serial.clone().or(self.serial),
            custom_ssid: self.custom_ssid || prev.custom_ssid,
            bssid: prev.bssid.clone().or(self.bssid),
            security: self.security.or(prev.security),
            confirmed: self.confirmed || prev.confirmed,
        }
    }
}

/// Non-sensitive persisted Wi-Fi Direct device record (either backed by a stored passphrase or
/// metadata-only for open/factory-default verified devices).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedWifiDeviceRecord {
    pub device_key: String,
    pub ssid: String,
    pub has_secret: bool,
    pub identity: WifiDeviceIdentity,
    pub updated_at: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PersistedSecretEntry {
    pub(crate) ssid: String,
    pub(crate) scheme: String,
    pub(crate) ciphertext_b64: String,
    pub(crate) updated_at: i64,
    #[serde(flatten, default)]
    pub(crate) identity: WifiDeviceIdentity,
}

impl fmt::Debug for PersistedSecretEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistedSecretEntry")
            .field("ssid", &self.ssid)
            .field("scheme", &self.scheme)
            .field("ciphertext_b64", &"[REDACTED]")
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

impl Drop for PersistedSecretEntry {
    fn drop(&mut self) {
        // SAFETY: Writing `0u8` keeps `String` valid UTF-8 before deallocation.
        unsafe {
            zero_bytes(self.ciphertext_b64.as_bytes_mut());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedDeviceMeta {
    pub(crate) ssid: String,
    pub(crate) updated_at: i64,
    #[serde(flatten, default)]
    pub(crate) identity: WifiDeviceIdentity,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedSecretsFile {
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) entries: BTreeMap<String, PersistedSecretEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) devices: BTreeMap<String, PersistedDeviceMeta>,
}

/// Staged in-memory Wi-Fi Direct credential or metadata update committed atomically in one write.
#[derive(Clone)]
pub enum StagedWifiSecretUpdate {
    SetCredential {
        device_key: String,
        ssid: String,
        passphrase: SecretPassphrase,
        identity: WifiDeviceIdentity,
    },
    UpsertIdentity {
        device_key: String,
        ssid: String,
        identity: WifiDeviceIdentity,
    },
}

#[derive(Clone, Default)]
struct SecretStoreState {
    entries: BTreeMap<String, PersistedSecretEntry>,
    devices: BTreeMap<String, PersistedDeviceMeta>,
}

/// Thread-safe local credential store backed by `{state_dir}/wifi_secrets.json` (or in-memory for
/// tests).
pub struct WifiSecretStore {
    path: Option<PathBuf>,
    rejected_reason: Option<String>,
    state: Mutex<SecretStoreState>,
}

impl fmt::Debug for WifiSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.state.lock().map(|g| g.entries.len()).unwrap_or(0);
        f.debug_struct("WifiSecretStore")
            .field("path", &self.path)
            .field("rejected", &self.rejected_reason.is_some())
            .field("entry_count", &count)
            .finish()
    }
}

impl WifiSecretStore {
    /// Creates an in-memory credential store without touching the filesystem (for unit tests).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            rejected_reason: None,
            state: Mutex::new(SecretStoreState::default()),
        }
    }

    /// Creates a fail-closed store that rejects all credential reads and writes (used when the
    /// on-disk credential file or directory failed security verification during service startup).
    pub fn rejected(reason: impl Into<String>) -> Self {
        Self {
            path: None,
            rejected_reason: Some(reason.into()),
            state: Mutex::new(SecretStoreState::default()),
        }
    }

    /// Returns an error if this store failed security verification and refuses credential I/O.
    pub fn ensure_writable(&self) -> Result<()> {
        if let Some(reason) = &self.rejected_reason {
            bail!("无线直连凭据库不可用：{reason}");
        }
        Ok(())
    }

    /// Opens or initializes the persistent credential store at `{state_dir}/wifi_secrets.json`.
    ///
    /// First replays any pending atomic setup commit journal under `{state_dir}`. If the existing
    /// file is unreadable as valid JSON or uses an unsupported schema version, it is quarantined
    /// by renaming with a timestamp suffix (preserving file permissions) and the store starts
    /// empty with a warning.
    pub fn open(state_dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = state_dir.into();
        let _ = state_commit::recover_pending_commit(&dir)?;
        let path = dir.join(WIFI_SECRETS_FILE);
        let mut store_state = SecretStoreState::default();
        if fs::symlink_metadata(&path).is_ok() {
            let raw = read_verified_private_secret_file(&path)?;
            match parse_persisted_secrets_file(raw.as_slice()) {
                Ok(parsed) => {
                    store_state.entries = parsed.entries;
                    store_state.devices = parsed.devices;
                }
                Err(err) => {
                    let lock = StateMutationLock::acquire(&dir)?;
                    let _ = state_commit::recover_pending_commit_locked(&dir, &lock)?;
                    if fs::symlink_metadata(&path).is_ok() {
                        let reread = read_verified_private_secret_file(&path)?;
                        match parse_persisted_secrets_file(reread.as_slice()) {
                            Ok(parsed) => {
                                store_state.entries = parsed.entries;
                                store_state.devices = parsed.devices;
                            }
                            Err(err2) => {
                                let quarantined = quarantine_corrupt_secret_file(&path)?;
                                agent_warn!(
                                    "wifi",
                                    "无线直连凭据文件损坏，已隔离至 {} 并以空凭据库启动 reason={err2} initial={err}",
                                    quarantined.display()
                                );
                            }
                        }
                    }
                }
            }
        }
        Ok(Self {
            path: Some(path),
            rejected_reason: None,
            state: Mutex::new(store_state),
        })
    }

    /// Returns the backing file path when persistent, or `None` for in-memory stores.
    pub fn file_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Encrypts/encodes and atomically persists a passphrase for `device_key`, preserving any
    /// previously stored non-sensitive identity metadata.
    pub fn set(&self, device_key: &str, ssid: &str, passphrase: SecretPassphrase) -> Result<()> {
        let update = StagedWifiSecretUpdate::SetCredential {
            device_key: device_key.to_owned(),
            ssid: ssid.to_owned(),
            passphrase,
            identity: WifiDeviceIdentity::default(),
        };
        self.apply_staged_updates(&[update])
    }

    /// Validates, encrypts, and commits a batch of staged updates under a cross-process exclusive
    /// lock (re-reading the latest on-disk file first so concurrent writers never clobber each
    /// other).
    pub fn apply_staged_updates(&self, updates: &[StagedWifiSecretUpdate]) -> Result<()> {
        self.ensure_writable()?;
        if updates.is_empty() {
            return Ok(());
        }
        // Lock order: StateMutationLock (1) -> WifiSecretStore::state (3).
        let _lock = self.acquire_mutation_lock()?;
        let mut guard = self.state.lock().expect("wifi secret store lock poisoned");
        self.reload_under_mutation_lock(&mut guard)?;
        let mut next = guard.clone();
        let now = crate::state::unix_now();
        for update in updates {
            apply_update_to_state(&mut next, update, now)?;
        }
        self.flush_locked(&next)?;
        *guard = next;
        Ok(())
    }

    /// Updates the in-memory cache after an atomic dual-file commit has succeeded on disk.
    pub(crate) fn apply_committed_snapshot(&self, doc: PersistedSecretsFile) {
        let mut guard = self.state.lock().expect("wifi secret store lock poisoned");
        guard.entries = doc.entries;
        guard.devices = doc.devices;
    }

    /// Loads the latest persisted (or in-memory) credential document under `StateMutationLock`
    /// for the single authoritative atomic identity write path (`state_commit`).
    pub(crate) fn snapshot_for_commit(
        &self,
        _lock: Option<&StateMutationLock>,
    ) -> Result<PersistedSecretsFile> {
        self.ensure_writable()?;
        if let Some(path) = &self.path {
            let disk = load_disk_state_strict(path)?;
            Ok(PersistedSecretsFile {
                version: SECRETS_SCHEMA_VERSION,
                entries: disk.entries,
                devices: disk.devices,
            })
        } else {
            let guard = self.state.lock().expect("wifi secret store lock poisoned");
            Ok(PersistedSecretsFile {
                version: SECRETS_SCHEMA_VERSION,
                entries: guard.entries.clone(),
                devices: guard.devices.clone(),
            })
        }
    }

    /// Validates and protects/encrypts a passphrase before writing the redo WAL journal.
    pub(crate) fn encrypt_passphrase_for_commit(
        passphrase: &SecretPassphrase,
    ) -> Result<(String, String)> {
        validate_passphrase(passphrase)?;
        let (scheme, ciphertext_b64) = protect_passphrase(passphrase.as_str().as_bytes())?;
        Ok((scheme.to_owned(), ciphertext_b64))
    }
    /// Retrieves and decrypts the stored credential for `device_key`, always verifying and
    /// refreshing from disk when persistent so removed/tampered files never serve stale memory.
    pub fn get(&self, device_key: &str) -> Result<Option<StoredWifiSecret>> {
        self.ensure_writable()?;
        let key = device_key.trim();
        let entry = {
            let guard = self.refresh_and_lock()?;
            guard.entries.get(key).cloned()
        };
        let Some(entry) = entry else {
            return Ok(None);
        };
        let plain = unprotect_passphrase(&entry.scheme, &entry.ciphertext_b64)?;
        let text = std::str::from_utf8(plain.as_slice())
            .context("解码无线直连凭据内容失败")?
            .to_owned();
        Ok(Some(StoredWifiSecret {
            ssid: entry.ssid.clone(),
            passphrase: SecretPassphrase::new(text),
            updated_at: entry.updated_at,
        }))
    }

    /// Retrieves and decrypts the stored credential for `device_key` ONLY when it matches the
    /// exact network `ssid` (preserving leading/trailing spaces). Returns `Ok(None)` when the
    /// stored entry is bound to a different SSID so a changed/spoofed AP never receives an old
    /// passphrase.
    pub fn get_for_ssid(&self, device_key: &str, ssid: &str) -> Result<Option<StoredWifiSecret>> {
        let Some(stored) = self.get(device_key)? else {
            return Ok(None);
        };
        if stored.ssid != ssid {
            agent_warn!(
                "wifi",
                "拒绝为变更后的无线网络名称返回旧密码 device={} stored_ssid={} current_ssid={}",
                device_key.trim(),
                stored.ssid,
                ssid
            );
            return Ok(None);
        }
        Ok(Some(stored))
    }

    /// Returns `true` when a local credential is currently stored for `device_key`.
    pub fn has(&self, device_key: &str) -> bool {
        if self.rejected_reason.is_some() {
            return false;
        }
        let key = device_key.trim();
        let Ok(guard) = self.refresh_and_lock() else {
            return false;
        };
        guard.entries.contains_key(key)
    }

    /// Returns `true` when a local credential is stored for `device_key` AND bound to exact `ssid`.
    pub fn has_for_ssid(&self, device_key: &str, ssid: &str) -> bool {
        if self.rejected_reason.is_some() {
            return false;
        }
        let key = device_key.trim();
        let Ok(guard) = self.refresh_and_lock() else {
            return false;
        };
        guard.entries.get(key).is_some_and(|e| e.ssid == ssid)
    }

    /// Removes the stored credential and metadata for `device_key` under a cross-process lock,
    /// verifying permissions before deleting the file when empty.
    pub fn remove(&self, device_key: &str) -> Result<bool> {
        self.ensure_writable()?;
        let key = device_key.trim();
        // Lock order: StateMutationLock (1) -> WifiSecretStore::state (3).
        let _lock = self.acquire_mutation_lock()?;
        let mut guard = self.state.lock().expect("wifi secret store lock poisoned");
        self.reload_under_mutation_lock(&mut guard)?;
        let mut next = guard.clone();
        let existed = next.entries.remove(key).is_some() | next.devices.remove(key).is_some();
        if existed {
            self.flush_locked(&next)?;
            *guard = next;
        }
        Ok(existed)
    }

    /// Clears all stored credentials and device metadata from memory and removes the backing file
    /// only after verifying file permissions/ACL.
    pub fn clear_all(&self) -> Result<()> {
        self.ensure_writable()?;
        // Lock order: StateMutationLock (1) -> WifiSecretStore::state (3).
        let _lock = self.acquire_mutation_lock()?;
        let mut guard = self.state.lock().expect("wifi secret store lock poisoned");
        self.reload_under_mutation_lock(&mut guard)?;
        let next = SecretStoreState::default();
        self.flush_locked(&next)?;
        *guard = next;
        Ok(())
    }

    /// Returns a sorted list of `device_key`s that currently have stored credentials (never secrets).
    pub fn list_device_keys(&self) -> Vec<String> {
        if self.rejected_reason.is_some() {
            return Vec::new();
        }
        let Ok(guard) = self.refresh_and_lock() else {
            return Vec::new();
        };
        guard.entries.keys().cloned().collect()
    }

    /// Returns sorted non-sensitive persisted device records (both password-backed and
    /// metadata-only entries, never returning passphrases).
    pub fn list_persisted_devices(&self) -> Vec<PersistedWifiDeviceRecord> {
        if self.rejected_reason.is_some() {
            return Vec::new();
        }
        let Ok(guard) = self.refresh_and_lock() else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(guard.entries.len() + guard.devices.len());
        for (key, entry) in &guard.entries {
            out.push(PersistedWifiDeviceRecord {
                device_key: key.clone(),
                ssid: entry.ssid.clone(),
                has_secret: true,
                identity: entry.identity.clone(),
                updated_at: entry.updated_at,
            });
        }
        for (key, meta) in &guard.devices {
            if guard.entries.contains_key(key) {
                continue;
            }
            out.push(PersistedWifiDeviceRecord {
                device_key: key.clone(),
                ssid: meta.ssid.clone(),
                has_secret: false,
                identity: meta.identity.clone(),
                updated_at: meta.updated_at,
            });
        }
        out.sort_by(|a, b| a.device_key.cmp(&b.device_key));
        out
    }

    fn acquire_mutation_lock(&self) -> Result<Option<StateMutationLock>> {
        let Some(path) = &self.path else {
            return Ok(None);
        };
        let parent = path.parent().context("无线直连凭据文件路径无效")?;
        let lock = StateMutationLock::acquire(parent)?;
        let _ = state_commit::recover_pending_commit_locked(parent, &lock)?;
        Ok(Some(lock))
    }

    fn reload_under_mutation_lock(&self, guard: &mut SecretStoreState) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        *guard = load_disk_state_strict(path)?;
        Ok(())
    }

    /// Replays any pending WAL commit BEFORE locking `self.state` so `StateMutationLock` is never
    /// acquired while holding an in-memory store mutex.
    fn refresh_and_lock(&self) -> Result<std::sync::MutexGuard<'_, SecretStoreState>> {
        let recover_res = if let Some(path) = &self.path
            && let Some(parent) = path.parent()
        {
            state_commit::recover_pending_commit(parent)
        } else {
            Ok(false)
        };
        let mut guard = self.state.lock().expect("wifi secret store lock poisoned");
        if let Err(err) = recover_res {
            guard.entries.clear();
            guard.devices.clear();
            return Err(err);
        }
        if let Some(path) = &self.path {
            match load_disk_state_strict(path) {
                Ok(fresh) => *guard = fresh,
                Err(err) => {
                    guard.entries.clear();
                    guard.devices.clear();
                    return Err(err);
                }
            }
        }
        Ok(guard)
    }

    fn flush_locked(&self, state: &SecretStoreState) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if state.entries.is_empty() && state.devices.is_empty() {
            let _ = remove_verified_private_secret_file(path)
                .context("安全删除空无线直连凭据文件失败")?;
            return Ok(());
        }
        let file_data = PersistedSecretsFile {
            version: SECRETS_SCHEMA_VERSION,
            entries: state.entries.clone(),
            devices: state.devices.clone(),
        };
        let bytes = ZeroizingBytes::new(
            serde_json::to_vec_pretty(&file_data).context("序列化无线直连凭据失败")?,
        );
        write_private_secret_atomic(path, bytes.as_slice())
    }
}

fn load_disk_state_strict(path: &Path) -> Result<SecretStoreState> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(SecretStoreState::default());
    }
    let raw = read_verified_private_secret_file(path)?;
    let parsed = parse_persisted_secrets_file(raw.as_slice())?;
    Ok(SecretStoreState {
        entries: parsed.entries,
        devices: parsed.devices,
    })
}

fn apply_update_to_state(
    state: &mut SecretStoreState,
    update: &StagedWifiSecretUpdate,
    now: i64,
) -> Result<()> {
    match update {
        StagedWifiSecretUpdate::SetCredential {
            device_key,
            ssid,
            passphrase,
            identity,
        } => {
            let key = device_key.trim();
            ensure!(!key.is_empty(), "设备标识不能为空");
            ensure!(!ssid.trim().is_empty(), "网络名称不能为空");
            ensure!(
                !ssid.bytes().any(|b| b.is_ascii_control()),
                "网络名称不能包含控制字符"
            );
            validate_passphrase(passphrase)?;
            let (scheme, ciphertext_b64) = protect_passphrase(passphrase.as_str().as_bytes())?;
            let existing_id = if let Some(prev) = state.entries.get(key) {
                ensure!(
                    prev.ssid == *ssid,
                    "无线网络名称与已保存凭据不一致，拒绝覆盖凭据绑定"
                );
                prev.identity.ensure_compatible_with(identity)?;
                Some(prev.identity.clone())
            } else if let Some(prev) = state.devices.get(key) {
                ensure!(
                    prev.ssid == *ssid,
                    "无线网络名称与已保存记录不一致，拒绝覆盖身份绑定"
                );
                prev.identity.ensure_compatible_with(identity)?;
                Some(prev.identity.clone())
            } else {
                None
            };
            let final_identity = match existing_id {
                Some(prev) => identity.clone().merged_over(&prev),
                None => identity.clone(),
            };
            state.devices.remove(key);
            state.entries.insert(
                key.to_owned(),
                PersistedSecretEntry {
                    ssid: ssid.to_owned(),
                    scheme: scheme.to_owned(),
                    ciphertext_b64,
                    updated_at: now,
                    identity: final_identity,
                },
            );
        }
        StagedWifiSecretUpdate::UpsertIdentity {
            device_key,
            ssid,
            identity,
        } => {
            let key = device_key.trim();
            ensure!(!key.is_empty(), "设备标识不能为空");
            ensure!(!ssid.trim().is_empty(), "网络名称不能为空");
            ensure!(
                !ssid.bytes().any(|b| b.is_ascii_control()),
                "网络名称不能包含控制字符"
            );
            if let Some(entry) = state.entries.get_mut(key) {
                ensure!(
                    entry.ssid == *ssid,
                    "无线网络名称与已保存凭据不一致，拒绝覆盖凭据绑定"
                );
                entry.identity.ensure_compatible_with(identity)?;
                entry.identity = identity.clone().merged_over(&entry.identity);
                entry.updated_at = now;
            } else if let Some(meta) = state.devices.get_mut(key) {
                ensure!(
                    meta.ssid == *ssid,
                    "无线网络名称与已保存记录不一致，拒绝覆盖身份绑定"
                );
                meta.identity.ensure_compatible_with(identity)?;
                meta.identity = identity.clone().merged_over(&meta.identity);
                meta.updated_at = now;
            } else {
                state.devices.insert(
                    key.to_owned(),
                    PersistedDeviceMeta {
                        ssid: ssid.to_owned(),
                        updated_at: now,
                        identity: identity.clone(),
                    },
                );
            }
        }
    }
    Ok(())
}

fn validate_passphrase(passphrase: &SecretPassphrase) -> Result<()> {
    let s = passphrase.as_str();
    ensure!(!s.is_empty(), "连接密码不能为空");
    ensure!(
        s.len() <= MAX_PASSPHRASE_BYTES,
        "连接密码长度不能超过 {MAX_PASSPHRASE_BYTES} 字节"
    );
    ensure!(
        !s.bytes().any(|b| b.is_ascii_control()),
        "连接密码不能包含控制字符"
    );
    Ok(())
}

fn parse_persisted_secrets_file(raw: &[u8]) -> Result<PersistedSecretsFile> {
    let parsed: PersistedSecretsFile =
        serde_json::from_slice(raw).context("解析无线直连凭据文件失败")?;
    ensure!(
        parsed.version == SECRETS_SCHEMA_VERSION,
        "不支持的无线直连凭据文件版本"
    );
    Ok(parsed)
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
