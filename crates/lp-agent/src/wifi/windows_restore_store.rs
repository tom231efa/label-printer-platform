//! Windows secondary-NIC route/DNS isolation snapshot persistence (`{state_dir}/wifi_nic_restore.json`)
//! and deterministic crash-recovery planning.

use super::{ISOLATED_INTERFACE_METRIC, audit, canonical_nic_key};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

/// Relative filename under `state_dir` storing pre-isolation Windows NIC network attributes.
///
/// Contains only adapter GUID, interface index, metric/route flags, and DNS settings — never
/// stores Wi-Fi passphrases or secrets.
pub const WIFI_NIC_RESTORE_FILE: &str = "wifi_nic_restore.json";

/// Advisory exclusive lock file serializing all reads, merges, writes, removals, and quarantine
/// operations on [`WIFI_NIC_RESTORE_FILE`] across threads and processes.
pub const WIFI_NIC_RESTORE_LOCK_FILE: &str = ".wifi_nic_restore.lock";

/// Infix appended when quarantining a corrupt restore file (`wifi_nic_restore.json.corrupt.<ts>`).
pub const WIFI_NIC_RESTORE_CORRUPT_INFIX: &str = ".corrupt.";

const RESTORE_SCHEMA_VERSION: u32 = 1;

/// Snapshot of IPv4 `MIB_IPINTERFACE_ROW` attributes modified during secondary-NIC isolation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsIpInterfaceSnapshot {
    pub use_automatic_metric: bool,
    pub metric: u32,
    pub disable_default_routes: bool,
}

/// Snapshot of IPv4 `DNS_INTERFACE_SETTINGS` (V1) attributes captured before isolation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsDnsSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_list: Option<String>,
    pub registration_enabled: u32,
    pub register_adapter_name: u32,
    pub enable_llmnr: u32,
    pub query_adapter_name: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_name_server: Option<String>,
}

/// Restoration lifecycle state of one persisted Windows secondary-NIC baseline record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsRestoreEntryState {
    /// Entry belongs to an active or crashed agent-managed temporary WLAN association.
    #[default]
    ActiveAgentAssociation,
    /// Another/user WLAN association superseded the agent's connection; zero OS writes were issued
    /// so the user's Wi-Fi stayed intact, while interface-level IP/DNS settings still await
    /// restoration once the NIC is no longer occupied.
    AssociationSupersededPendingInterfaceRestore,
}

/// Persisted baseline snapshot for one isolated secondary Wi-Fi NIC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsNicRestoreEntry {
    /// Canonical uppercase braced interface GUID (`{XXXXXXXX-...}`).
    pub nic_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_index: Option<u32>,
    pub ip_interface: WindowsIpInterfaceSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns: Option<WindowsDnsSnapshot>,
    /// Unique temporary `<WLANProfile><name>` (`lp-agent-wd-...`) established by this agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_name: Option<String>,
    /// Raw SSID associated by this agent connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssid: Option<String>,
    /// Normalized BSSID associated by this agent connection, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bssid: Option<String>,
    /// Whether the entry still tracks an active agent association or only pending interface
    /// restoration after user takeover.
    #[serde(default)]
    pub restore_state: WindowsRestoreEntryState,
    pub captured_at: i64,
}

/// Explicit outcome of loading `wifi_nic_restore.json` under lock while accounting for corrupt
/// restore backups so callers never mistake a quarantined/corrupt file for a clean restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsRestoreLoadOutcome {
    pub file: WindowsNicRestoreFile,
    /// Set when the live `wifi_nic_restore.json` was corrupt/unreadable/unknown-version and
    /// quarantined during this load.
    pub newly_quarantined_reason: Option<String>,
    /// Sorted paths of all quarantined corrupt restore backups currently present in `state_dir`.
    pub quarantined_corrupt_files: Vec<PathBuf>,
}

impl WindowsRestoreLoadOutcome {
    /// Returns `true` when either the live file was just quarantined or any quarantined corrupt
    /// backup remains in `state_dir`.
    pub fn has_corrupt_restore_evidence(&self) -> bool {
        self.newly_quarantined_reason.is_some() || !self.quarantined_corrupt_files.is_empty()
    }
}

/// Strictly read-only diagnostic snapshot of `wifi_nic_restore.json` and any quarantined backups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowsRestoreInspection {
    pub restore_file_exists: bool,
    pub pending_entries: Vec<WindowsNicRestoreEntry>,
    pub superseded_nic_ids: Vec<String>,
    pub live_file_corrupt_error: Option<String>,
    pub corrupt_backup_files: Vec<String>,
}

/// On-disk JSON document `{state_dir}/wifi_nic_restore.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsNicRestoreFile {
    pub version: u32,
    pub entries: BTreeMap<String, WindowsNicRestoreEntry>,
}

impl Default for WindowsNicRestoreFile {
    fn default() -> Self {
        Self {
            version: RESTORE_SCHEMA_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

/// Atomic file store managing `{state_dir}/wifi_nic_restore.json`.
#[derive(Debug, Clone)]
pub struct WindowsNicRestoreStore {
    path: PathBuf,
}

impl WindowsNicRestoreStore {
    pub fn new(state_dir: impl Into<PathBuf>) -> Self {
        Self {
            path: state_dir.into().join(WIFI_NIC_RESTORE_FILE),
        }
    }

    pub fn file_path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// Loads the restore snapshot file, returning an empty document if it does not exist.
    pub fn load(&self) -> Result<WindowsNicRestoreFile> {
        self.with_restore_lock(false, true, || self.load_locked())
    }

    fn load_locked(&self) -> Result<WindowsNicRestoreFile> {
        if !self.path.exists() {
            return Ok(WindowsNicRestoreFile::default());
        }
        let meta = fs::symlink_metadata(&self.path).context("读取无线网卡恢复快照属性失败")?;
        ensure!(
            !meta.file_type().is_symlink() && meta.is_file(),
            "拒绝读取符号链接或非常规恢复快照文件"
        );
        let raw = fs::read(&self.path).context("读取无线网卡恢复快照失败")?;
        let parsed: WindowsNicRestoreFile =
            serde_json::from_slice(&raw).context("解析无线网卡恢复快照失败")?;
        ensure!(
            parsed.version == RESTORE_SCHEMA_VERSION,
            "不支持的无线网卡恢复快照版本"
        );
        Ok(parsed)
    }

    /// Persists `entry` only if no baseline snapshot already exists for `entry.nic_id`.
    ///
    /// Never overwrites an existing baseline so repeated connect attempts or crash recovery
    /// always restore the original pre-agent OS settings. Holds the shared in-process +
    /// cross-process restore lock across the entire read-merge-write sequence so concurrent
    /// multi-NIC saves never lose entries.
    pub fn record_if_absent(&self, mut entry: WindowsNicRestoreEntry) -> Result<bool> {
        let key = canonical_nic_key(&entry.nic_id);
        ensure!(!key.is_empty(), "无线网卡标识不能为空");
        entry.nic_id = key.clone();

        self.with_restore_lock(true, false, || {
            let (mut file, _) = self.load_or_quarantine_with_status_locked()?;
            if file.entries.contains_key(&key) {
                return Ok(false);
            }
            file.entries.insert(key, entry);
            self.flush_locked(&file)?;
            Ok(true)
        })
    }

    /// Updates only the live association identity (`profile_name`, `ssid`, `bssid`) of an existing
    /// restore snapshot entry without ever modifying the saved pre-agent IP/DNS baseline, and
    /// marks the entry back to [`WindowsRestoreEntryState::ActiveAgentAssociation`].
    pub fn update_association_metadata(
        &self,
        nic_id: &str,
        profile_name: Option<String>,
        ssid: Option<String>,
        bssid: Option<String>,
    ) -> Result<bool> {
        let key = canonical_nic_key(nic_id);
        ensure!(!key.is_empty(), "无线网卡标识不能为空");
        self.with_restore_lock(true, false, || {
            let mut file = self.load_locked()?;
            let Some(entry) = file.entries.get_mut(&key) else {
                return Ok(false);
            };
            entry.profile_name = profile_name;
            entry.ssid = ssid;
            entry.bssid = bssid;
            entry.restore_state = WindowsRestoreEntryState::ActiveAgentAssociation;
            self.flush_locked(&file)?;
            Ok(true)
        })
    }

    /// Marks an existing restore entry as superseded by another/user WLAN association while
    /// preserving the original pre-agent IP/DNS baseline intact for later restoration.
    pub fn mark_superseded_pending_interface_restore(&self, nic_id: &str) -> Result<bool> {
        let key = canonical_nic_key(nic_id);
        ensure!(!key.is_empty(), "无线网卡标识不能为空");
        self.with_restore_lock(false, false, || {
            if !self.path.exists() {
                return Ok(false);
            }
            let mut file = self.load_locked()?;
            let Some(entry) = file.entries.get_mut(&key) else {
                return Ok(false);
            };
            if entry.restore_state
                == WindowsRestoreEntryState::AssociationSupersededPendingInterfaceRestore
            {
                return Ok(true);
            }
            entry.restore_state =
                WindowsRestoreEntryState::AssociationSupersededPendingInterfaceRestore;
            self.flush_locked(&file)?;
            Ok(true)
        })
    }

    /// Returns the recorded baseline entry for `nic_id`, if present (strictly read-only).
    pub fn get(&self, nic_id: &str) -> Result<Option<WindowsNicRestoreEntry>> {
        let key = canonical_nic_key(nic_id);
        self.with_restore_lock(false, true, || {
            Ok(self.load_locked()?.entries.get(&key).cloned())
        })
    }

    /// Lists all persisted entries sorted by canonical `nic_id` (strictly read-only).
    pub fn list_entries(&self) -> Result<Vec<WindowsNicRestoreEntry>> {
        Ok(self.load()?.entries.into_values().collect())
    }

    /// Loads the restore snapshot file under the shared restore lock while reporting ANY corrupt
    /// live file (quarantined in place without widening permissions) AND any previously
    /// quarantined `.corrupt.*` backups in `state_dir`.
    ///
    /// Returns `Err` on symlink/non-regular file violations, I/O read errors, or quarantine rename
    /// failures.
    pub fn load_with_corrupt_status(&self) -> Result<WindowsRestoreLoadOutcome> {
        self.with_restore_lock(false, false, || {
            let (file, newly_quarantined_reason) = self.load_or_quarantine_with_status_locked()?;
            let quarantined_corrupt_files = self.list_quarantined_corrupt_files_locked()?;
            Ok(WindowsRestoreLoadOutcome {
                file,
                newly_quarantined_reason,
                quarantined_corrupt_files,
            })
        })
    }

    /// Strictly read-only diagnostic inspection of `wifi_nic_restore.json` and any quarantined
    /// corrupt backups in `state_dir` (never quarantines or mutates disk).
    pub fn inspect_readonly(&self) -> WindowsRestoreInspection {
        let restore_file_exists = self.path.exists();
        let (pending_entries, superseded_nic_ids, live_file_corrupt_error) = match self.load() {
            Ok(file) => {
                let entries: Vec<WindowsNicRestoreEntry> = file.entries.into_values().collect();
                let superseded = entries
                    .iter()
                    .filter(|e| {
                        e.restore_state
                            == WindowsRestoreEntryState::AssociationSupersededPendingInterfaceRestore
                    })
                    .map(|e| e.nic_id.clone())
                    .collect();
                (entries, superseded, None)
            }
            Err(err) => (Vec::new(), Vec::new(), Some(err.to_string())),
        };
        let corrupt_backup_files = self
            .list_quarantined_corrupt_files_locked()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned))
            .collect();
        WindowsRestoreInspection {
            restore_file_exists,
            pending_entries,
            superseded_nic_ids,
            live_file_corrupt_error,
            corrupt_backup_files,
        }
    }

    fn load_or_quarantine_with_status_locked(
        &self,
    ) -> Result<(WindowsNicRestoreFile, Option<String>)> {
        let meta = match fs::symlink_metadata(&self.path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok((WindowsNicRestoreFile::default(), None));
            }
            Err(err) => return Err(err).context("读取无线网卡恢复快照属性失败"),
        };
        ensure!(
            !meta.file_type().is_symlink() && meta.is_file(),
            "拒绝读取符号链接或非常规恢复快照文件"
        );
        let raw = match fs::read(&self.path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok((WindowsNicRestoreFile::default(), None));
            }
            Err(err) => return Err(err).context("读取无线网卡恢复快照失败"),
        };
        let corrupt_reason = match serde_json::from_slice::<WindowsNicRestoreFile>(&raw) {
            Ok(parsed) if parsed.version == RESTORE_SCHEMA_VERSION => return Ok((parsed, None)),
            Ok(parsed) => format!("不支持的无线网卡恢复快照版本 ({})", parsed.version),
            Err(err) => format!("解析无线网卡恢复快照失败 ({err})"),
        };
        audit::quarantine_corrupt_restore_file(&self.path, &meta, &corrupt_reason)?;
        Ok((WindowsNicRestoreFile::default(), Some(corrupt_reason)))
    }

    fn list_quarantined_corrupt_files_locked(&self) -> Result<Vec<PathBuf>> {
        let Some(parent) = self.path.parent() else {
            return Ok(Vec::new());
        };
        let entries = match fs::read_dir(parent) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err).context("扫描无线网卡隔离备份目录失败"),
        };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if let Some(after_base) = name.strip_prefix(WIFI_NIC_RESTORE_FILE)
                && (after_base.starts_with(WIFI_NIC_RESTORE_CORRUPT_INFIX)
                    || after_base.starts_with(".corrupt-"))
            {
                found.push(entry.path());
            }
        }
        found.sort();
        Ok(found)
    }

    /// Removes `nic_id` from the restore file under lock, deleting the file from disk when no
    /// entries remain.
    pub fn remove(&self, nic_id: &str) -> Result<Option<WindowsNicRestoreEntry>> {
        let key = canonical_nic_key(nic_id);
        self.with_restore_lock(false, false, || {
            if !self.path.exists() {
                return Ok(None);
            }
            let mut file = self.load_locked()?;
            let removed = file.entries.remove(&key);
            if removed.is_some() {
                self.flush_locked(&file)?;
            }
            Ok(removed)
        })
    }

    fn with_restore_lock<T>(
        &self,
        create_parent: bool,
        allow_readonly_fallback: bool,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let parent = self.path.parent().context("无线网卡恢复快照路径无效")?;
        let proc_lock = in_process_restore_lock(parent);
        let _proc_guard = proc_lock.lock().unwrap_or_else(|e| e.into_inner());
        if create_parent {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建恢复快照目录失败: {}", parent.display()))?;
        }
        let _os_lock = if parent.exists() {
            match OsRestoreFileLock::acquire(parent) {
                Ok(lock) => Some(lock),
                Err(err)
                    if allow_readonly_fallback
                        && err.downcast_ref::<std::io::Error>().is_some_and(|io_err| {
                            io_err.kind() == std::io::ErrorKind::PermissionDenied
                        }) =>
                {
                    None
                }
                Err(err) => return Err(err),
            }
        } else {
            None
        };
        f()
    }

    fn flush_locked(&self, data: &WindowsNicRestoreFile) -> Result<()> {
        if data.entries.is_empty() {
            match fs::remove_file(&self.path) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(err) => return Err(err).context("删除空无线网卡恢复快照失败"),
            }
        }
        let parent = self.path.parent().context("无线网卡恢复快照路径无效")?;
        fs::create_dir_all(parent)
            .with_context(|| format!("创建恢复快照目录失败: {}", parent.display()))?;
        if let Ok(meta) = fs::symlink_metadata(&self.path) {
            ensure!(
                !meta.file_type().is_symlink() && meta.is_file(),
                "拒绝写入符号链接或非常规恢复快照文件"
            );
        }
        let bytes = serde_json::to_vec_pretty(data).context("序列化无线网卡恢复快照失败")?;
        let tmp = parent.join(format!(
            ".{WIFI_NIC_RESTORE_FILE}.tmp-{}",
            uuid::Uuid::new_v4()
        ));
        let mut file = open_private_new(&tmp)?;
        let write_res = file
            .write_all(&bytes)
            .and_then(|()| file.sync_all())
            .context("写入临时恢复快照文件失败");
        drop(file);
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(err) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(err).context("替换无线网卡恢复快照文件失败");
        }
        Ok(())
    }
}

fn in_process_restore_lock(dir: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

struct OsRestoreFileLock {
    file: File,
}

impl OsRestoreFileLock {
    fn acquire(state_dir: &Path) -> Result<Self> {
        let lock_path = state_dir.join(WIFI_NIC_RESTORE_LOCK_FILE);
        if let Ok(meta) = fs::symlink_metadata(&lock_path) {
            ensure!(
                !meta.file_type().is_symlink() && meta.is_file(),
                "恢复快照锁文件路径无效或为符号链接"
            );
        }
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
            #[cfg(target_os = "linux")]
            opts.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        let file = opts
            .open(&lock_path)
            .with_context(|| format!("打开恢复快照锁文件失败: {}", lock_path.display()))?;
        lock_restore_file_exclusive(&file)?;
        Ok(Self { file })
    }
}

impl Drop for OsRestoreFileLock {
    fn drop(&mut self) {
        let _ = unlock_restore_file_exclusive(&self.file);
    }
}

#[cfg(target_os = "linux")]
fn lock_restore_file_exclusive(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    let fd = file.as_raw_fd();
    loop {
        // SAFETY: `fd` is an open file descriptor owned by `file`.
        let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
        if rc == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err).context("获取恢复快照独占锁失败");
    }
}

#[cfg(target_os = "linux")]
fn unlock_restore_file_exclusive(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is an open file descriptor owned by `file`.
    let rc = unsafe { libc::flock(fd, libc::LOCK_UN) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error()).context("释放恢复快照独占锁失败")
    }
}

#[cfg(windows)]
fn lock_restore_file_exclusive(file: &File) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{GetLastError, HANDLE},
        Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LockFileEx},
        System::IO::OVERLAPPED,
    };
    let handle = file.as_raw_handle() as HANDLE;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    // SAFETY: `handle` is an open file handle owned by `file`; `ov` is zero-initialized.
    let ok = unsafe {
        LockFileEx(
            handle,
            LOCKFILE_EXCLUSIVE_LOCK,
            0,
            u32::MAX,
            u32::MAX,
            &mut ov,
        )
    };
    if ok == 0 {
        anyhow::bail!("获取恢复快照独占锁失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(())
}

#[cfg(windows)]
fn unlock_restore_file_exclusive(file: &File) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{GetLastError, HANDLE},
        Storage::FileSystem::UnlockFileEx,
        System::IO::OVERLAPPED,
    };
    let handle = file.as_raw_handle() as HANDLE;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    // SAFETY: `handle` is an open file handle owned by `file`; `ov` is zero-initialized.
    let ok = unsafe { UnlockFileEx(handle, 0, u32::MAX, u32::MAX, &mut ov) };
    if ok == 0 {
        anyhow::bail!("释放恢复快照独占锁失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn lock_restore_file_exclusive(_file: &File) -> Result<()> {
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn unlock_restore_file_exclusive(_file: &File) -> Result<()> {
    Ok(())
}

fn open_private_new(path: &Path) -> Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path).context("创建临时恢复快照文件失败")
}

/// Returns the isolated IPv4 interface target settings applied to secondary Wi-Fi adapters.
pub const fn isolated_ip_interface_target() -> WindowsIpInterfaceSnapshot {
    WindowsIpInterfaceSnapshot {
        use_automatic_metric: false,
        metric: ISOLATED_INTERFACE_METRIC,
        disable_default_routes: true,
    }
}

/// Returns the isolated DNS settings applied to secondary Wi-Fi adapters while associated with a
/// printer SoftAP (disabling DNS registration, LLMNR, adapter-name suffix queries, and static DNS).
pub fn isolated_dns_target() -> WindowsDnsSnapshot {
    WindowsDnsSnapshot {
        domain: Some(String::new()),
        name_server: Some(String::new()),
        search_list: Some(String::new()),
        registration_enabled: 0,
        register_adapter_name: 0,
        enable_llmnr: 0,
        query_adapter_name: 0,
        profile_name_server: None,
    }
}

/// Declarative recovery step emitted by [`build_restore_plan`] / [`build_restore_plan_excluding_in_use`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreAction {
    /// Entry matched a NIC currently in use by an active lease of this running agent process and
    /// must remain untouched with its restore entry preserved.
    SkipInUse {
        nic_id: String,
    },
    /// Entry matched a currently protected primary uplink interface and must never be touched.
    SkipProtected {
        nic_id: String,
    },
    DisconnectWlan {
        nic_id: String,
    },
    RestoreIpInterface {
        nic_id: String,
        if_index: Option<u32>,
        settings: WindowsIpInterfaceSnapshot,
    },
    RestoreDns {
        nic_id: String,
        settings: WindowsDnsSnapshot,
    },
    RemoveSnapshotEntry {
        nic_id: String,
    },
}

/// Builds a deterministic recovery plan from persisted [`WindowsNicRestoreEntry`] items while
/// unconditionally refusing to touch any adapter currently protecting the primary uplink.
pub fn build_restore_plan(
    entries: &[WindowsNicRestoreEntry],
    protected_nic_ids: &HashSet<String>,
    protected_if_indices: &HashSet<u32>,
    disconnect_wlan: bool,
) -> Vec<RestoreAction> {
    build_restore_plan_excluding_in_use(
        entries,
        protected_nic_ids,
        protected_if_indices,
        &HashSet::new(),
        disconnect_wlan,
    )
}

/// Builds a deterministic recovery plan from persisted [`WindowsNicRestoreEntry`] items while
/// excluding both currently in-use NICs of this running agent process and protected primary
/// uplink interfaces.
pub fn build_restore_plan_excluding_in_use(
    entries: &[WindowsNicRestoreEntry],
    protected_nic_ids: &HashSet<String>,
    protected_if_indices: &HashSet<u32>,
    in_use_nic_ids: &HashSet<String>,
    disconnect_wlan: bool,
) -> Vec<RestoreAction> {
    let normalized_in_use: HashSet<String> = in_use_nic_ids
        .iter()
        .map(|id| canonical_nic_key(id))
        .collect();
    let normalized_protected: HashSet<String> = protected_nic_ids
        .iter()
        .map(|id| canonical_nic_key(id))
        .collect();
    let mut actions = Vec::new();
    for entry in entries {
        let key = canonical_nic_key(&entry.nic_id);
        if normalized_in_use.contains(&key) {
            actions.push(RestoreAction::SkipInUse { nic_id: key });
            continue;
        }
        let is_protected = normalized_protected.contains(&key)
            || entry
                .if_index
                .is_some_and(|idx| protected_if_indices.contains(&idx));
        if is_protected {
            actions.push(RestoreAction::SkipProtected { nic_id: key });
            continue;
        }
        if disconnect_wlan {
            actions.push(RestoreAction::DisconnectWlan {
                nic_id: key.clone(),
            });
        }
        actions.push(RestoreAction::RestoreIpInterface {
            nic_id: key.clone(),
            if_index: entry.if_index,
            settings: entry.ip_interface,
        });
        if let Some(dns) = &entry.dns {
            actions.push(RestoreAction::RestoreDns {
                nic_id: key.clone(),
                settings: dns.clone(),
            });
        }
        actions.push(RestoreAction::RemoveSnapshotEntry { nic_id: key });
    }
    actions
}
