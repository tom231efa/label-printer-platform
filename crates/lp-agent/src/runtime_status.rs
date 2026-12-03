//! Local runtime busy-print status, exclusive setup process lock, setup draining guard, and
//! process-identity-verified service-pause recovery markers.
//!
//! Enables `lp-agent setup` re-runs and daemon processes to:
//! 1. Enforce single-instance `lp-agent setup` execution via non-blocking [`SetupProcessLock`]
//!    (`.setup.lock`).
//! 2. Signal the running background daemon via [`SetupDrainGuard`] (`.setup-draining`) to stop
//!    accepting new print jobs while setup waits for in-flight writes to finish.
//! 3. Bind `runtime_status.json`, `.setup-paused-service`, and `.setup-draining` to the creator's
//!    full [`ProcessIdentity`] (`pid` + OS start time + Linux `boot_id`) so OS PID reuse or
//!    reboots are never mistaken for a live owner.
//! 4. Share cross-platform stop-confirmation validation (`verify_stop_reached`) tested on Linux.

#[path = "runtime_lock.rs"]
mod host_lock;

use crate::{service::private_acl, state::unix_now};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

/// File under `{state_dir}` reporting active print write count and owner process identity.
pub const RUNTIME_STATUS_FILE: &str = "runtime_status.json";

/// Recovery marker under `{state_dir}` created while `lp-agent setup` temporarily pauses the
/// background service; deleted only after the service is confirmed running again.
pub const SETUP_PAUSED_MARKER_FILE: &str = ".setup-paused-service";

/// Non-blocking exclusive cross-process lock file held for the entire duration of `lp-agent setup`.
pub const SETUP_PROCESS_LOCK_FILE: &str = ".setup.lock";

/// Marker under `{state_dir}` created while `lp-agent setup` waits for in-flight prints to finish,
/// instructing the running daemon to reject new print dispatches with `AgentBusy`.
pub const SETUP_DRAINING_MARKER_FILE: &str = ".setup-draining";

/// Process-local active setup lock registry so concurrent in-process calls (e.g., async tasks in
/// tests) exclude each other deterministically alongside the OS file lock.
static ACTIVE_SETUP_LOCKS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

/// Unique OS process instance identity (immune to PID reuse and host reboots).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Monotonic OS process creation timestamp:
    /// - Linux: `/proc/{pid}/stat` field 22 (`starttime` in clock ticks since boot).
    /// - Windows: `GetProcessTimes` `CreationTime` FILETIME (100ns intervals since 1601).
    pub start_time: u64,
    /// Linux kernel boot UUID (`/proc/sys/kernel/random/boot_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
}

/// Result of querying a local OS process's live identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProcessQueryResult {
    Alive(ProcessIdentity),
    Dead,
    #[cfg_attr(not(windows), allow(dead_code))]
    AccessDenied,
}

/// Serialized contents of `{state_dir}/runtime_status.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeStatus {
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    pub active_writes: usize,
    pub updated_at: i64,
}

/// Serialized contents of `{state_dir}/.setup-paused-service`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupPausedMarker {
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    pub paused_at: i64,
}

/// Serialized contents of `{state_dir}/.setup-draining`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupDrainingMarker {
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    pub created_at: i64,
}

/// Exclusive non-blocking cross-process lock held for the full lifetime of `lp-agent setup`.
///
/// Acquires a host-wide setup mutex first (independent of `--state-dir`, so `--no-service` with a
/// different state directory cannot race against another setup touching the same OS service or
/// hardware) and then acquires `{state_dir}/.setup.lock`.
pub struct SetupProcessLock {
    file: File,
    key: PathBuf,
    _host_lock: host_lock::HostSetupLock,
}

impl SetupProcessLock {
    /// Attempts to acquire the machine-wide setup mutex and `{state_dir}/.setup.lock` without
    /// blocking.
    ///
    /// Returns `Ok(Some(lock))` when acquired, `Ok(None)` when another setup run currently holds
    /// the lock (even in a different `--state-dir`), or `Err` on filesystem/ACL/OS errors.
    pub fn try_acquire(state_dir: &Path) -> Result<Option<Self>> {
        let Some(host_lock) = host_lock::HostSetupLock::try_acquire()? else {
            return Ok(None);
        };
        private_acl::ensure_private_state_dir(state_dir)?;
        let key = normalize_lock_key(state_dir);
        {
            let mut active = ACTIVE_SETUP_LOCKS
                .get_or_init(|| Mutex::new(HashSet::new()))
                .lock()
                .expect("setup lock registry poisoned");
            if !active.insert(key.clone()) {
                return Ok(None);
            }
        }

        let lock_path = state_dir.join(SETUP_PROCESS_LOCK_FILE);
        let acquired = (|| -> Result<Option<File>> {
            if let Ok(meta) = fs::symlink_metadata(&lock_path) {
                ensure!(
                    !meta.file_type().is_symlink() && meta.is_file(),
                    "引导锁文件路径无效或为符号链接"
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
                .with_context(|| format!("打开引导锁文件失败: {}", lock_path.display()))?;
            let _ = private_acl::tighten_new_private_file(&lock_path, state_dir);
            if try_lock_exclusive_nonblocking(&file)? {
                Ok(Some(file))
            } else {
                Ok(None)
            }
        })();

        match acquired {
            Ok(Some(file)) => Ok(Some(Self {
                file,
                key,
                _host_lock: host_lock,
            })),
            Ok(None) => {
                release_local_lock_key(&key);
                Ok(None)
            }
            Err(err) => {
                release_local_lock_key(&key);
                Err(err)
            }
        }
    }
}

impl Drop for SetupProcessLock {
    fn drop(&mut self) {
        let _ = unlock_exclusive(&self.file);
        release_local_lock_key(&self.key);
    }
}

fn normalize_lock_key(state_dir: &Path) -> PathBuf {
    fs::canonicalize(state_dir).unwrap_or_else(|_| state_dir.to_path_buf())
}

fn release_local_lock_key(key: &Path) {
    if let Some(mutex) = ACTIVE_SETUP_LOCKS.get()
        && let Ok(mut active) = mutex.lock()
    {
        active.remove(key);
    }
}

/// RAII guard that writes `{state_dir}/.setup-draining` while `lp-agent setup` waits for active
/// prints to drain, causing the running daemon to refuse new print dispatches.
pub struct SetupDrainGuard {
    path: PathBuf,
    identity: Option<ProcessIdentity>,
    pid: u32,
}

impl SetupDrainGuard {
    /// Creates `{state_dir}/.setup-draining` under the caller's held [`SetupProcessLock`].
    pub fn enter(state_dir: &Path, _lock: &SetupProcessLock) -> Result<Self> {
        private_acl::ensure_private_state_dir(state_dir)?;
        let identity = current_process_identity();
        let pid = std::process::id();
        let path = state_dir.join(SETUP_DRAINING_MARKER_FILE);
        let guard = Self {
            path,
            identity,
            pid,
        };
        guard.write_marker()?;
        Ok(guard)
    }

    /// Refreshes the timestamp in `.setup-draining` while `lp-agent setup` continues waiting for
    /// long-running print jobs to drain.
    pub fn refresh(&self) -> Result<()> {
        self.write_marker()
    }

    fn write_marker(&self) -> Result<()> {
        let marker = SetupDrainingMarker {
            pid: self.pid,
            start_time: self.identity.as_ref().map(|i| i.start_time),
            boot_id: self.identity.as_ref().and_then(|i| i.boot_id.clone()),
            created_at: unix_now(),
        };
        let bytes = serde_json::to_vec(&marker).context("序列化排空标记失败")?;
        private_acl::write_private_file_atomic(&self.path, &bytes).context("写入引导排空标记失败")
    }
}

impl Drop for SetupDrainGuard {
    fn drop(&mut self) {
        if let Ok(raw) = fs::read_to_string(&self.path)
            && let Ok(parsed) = serde_json::from_str::<SetupDrainingMarker>(&raw)
            && !same_owner(
                self.pid,
                self.identity.as_ref(),
                parsed.pid,
                parsed.start_time,
                parsed.boot_id.as_deref(),
            )
        {
            return;
        }
        let _ = fs::remove_file(&self.path);
    }
}

/// Returns `true` when a live `lp-agent setup` process has marked `state_dir` as draining for
/// service pause, meaning the daemon MUST reject new print dispatches with `AgentBusy`.
///
/// Liveness is determined strictly by the creator's full [`ProcessIdentity`] (`pid` + OS creation
/// timestamp + Linux `boot_id`), so a long-running drain wait never silently expires while the
/// setup process is still alive.
pub fn is_setup_draining(state_dir: &Path) -> bool {
    let path = state_dir.join(SETUP_DRAINING_MARKER_FILE);
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(parsed) = serde_json::from_str::<SetupDrainingMarker>(&raw) else {
        return false;
    };
    is_recorded_identity_alive(parsed.pid, parsed.start_time, parsed.boot_id.as_deref())
}

/// Tracks active write count in `{state_dir}/runtime_status.json` for a running agent daemon.
#[derive(Debug)]
pub struct RuntimeStatusTracker {
    path: PathBuf,
    pid: u32,
    identity: Option<ProcessIdentity>,
    last_active_writes: AtomicUsize,
}

impl RuntimeStatusTracker {
    pub fn new(state_dir: &Path) -> Self {
        let tracker = Self {
            path: state_dir.join(RUNTIME_STATUS_FILE),
            pid: std::process::id(),
            identity: current_process_identity(),
            last_active_writes: AtomicUsize::new(0),
        };
        tracker.sync_active_writes(0);
        tracker
    }

    /// Returns the state directory backing this runtime status tracker.
    pub fn state_dir(&self) -> Option<&Path> {
        self.path.parent()
    }

    pub fn sync_active_writes(&self, active_writes: usize) {
        self.last_active_writes
            .store(active_writes, Ordering::Release);
        let Some(parent) = self.path.parent() else {
            return;
        };
        if !parent.exists() {
            return;
        }
        let status = RuntimeStatus {
            pid: self.pid,
            start_time: self.identity.as_ref().map(|i| i.start_time),
            boot_id: self.identity.as_ref().and_then(|i| i.boot_id.clone()),
            active_writes,
            updated_at: unix_now(),
        };
        if let Ok(bytes) = serde_json::to_vec(&status) {
            let _ = private_acl::write_private_file_atomic(&self.path, &bytes);
        }
    }

    /// Refreshes `updated_at` in `runtime_status.json` with the latest active-write count so
    /// long-running print jobs keep on-disk heartbeat timestamps fresh.
    pub fn refresh(&self) {
        self.sync_active_writes(self.last_active_writes.load(Ordering::Acquire));
    }

    pub fn clear(&self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Drop for RuntimeStatusTracker {
    fn drop(&mut self) {
        if let Ok(raw) = fs::read_to_string(&self.path)
            && let Ok(parsed) = serde_json::from_str::<RuntimeStatus>(&raw)
            && !same_owner(
                self.pid,
                self.identity.as_ref(),
                parsed.pid,
                parsed.start_time,
                parsed.boot_id.as_deref(),
            )
        {
            return;
        }
        let _ = fs::remove_file(&self.path);
    }
}

fn same_owner(
    my_pid: u32,
    my_id: Option<&ProcessIdentity>,
    disk_pid: u32,
    disk_start_time: Option<u64>,
    disk_boot_id: Option<&str>,
) -> bool {
    if disk_pid != my_pid {
        return false;
    }
    match my_id {
        Some(id) => disk_start_time == Some(id.start_time) && disk_boot_id == id.boot_id.as_deref(),
        None => disk_start_time.is_none(),
    }
}

/// Result of inspecting `{state_dir}/runtime_status.json` for a running background service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivePrintStatus {
    /// Positively confirmed live daemon process reporting `n` active print writes (`0` = idle).
    Live(usize),
    /// Status file is absent; cannot confirm whether the running service has active prints.
    Missing,
    /// Status file could not be read (permission denied or I/O error).
    Unreadable,
    /// Status file exists but is corrupt or unparseable JSON.
    Corrupt,
    /// Status file exists, but its recorded process identity is dead, rebooted, reused, or legacy.
    StaleOwner,
}

/// Inspects `{state_dir}/runtime_status.json` and requires POSITIVE live process-identity
/// confirmation even when `active_writes == 0`, so missing/corrupt/unreadable/stale status files
/// can never be mistaken for an idle running daemon.
pub fn read_active_print_status(state_dir: &Path) -> ActivePrintStatus {
    let path = state_dir.join(RUNTIME_STATUS_FILE);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return ActivePrintStatus::Missing;
        }
        Err(_) => return ActivePrintStatus::Unreadable,
    };
    let Ok(parsed) = serde_json::from_str::<RuntimeStatus>(&raw) else {
        return ActivePrintStatus::Corrupt;
    };
    if !is_recorded_identity_alive(parsed.pid, parsed.start_time, parsed.boot_id.as_deref()) {
        return ActivePrintStatus::StaleOwner;
    }
    ActivePrintStatus::Live(parsed.active_writes)
}

/// Reads the live active-print write count reported by a running background agent.
///
/// Returns `Some(n)` ONLY when the status file exists, parses cleanly, and its full
/// [`ProcessIdentity`] matches a live OS process (never expiring merely because a long print job
/// exceeds 600s). Missing, unreadable, corrupt, legacy (missing `start_time`), dead-PID,
/// rebooted, or reused-PID status files return `None`.
pub fn read_active_print_count(state_dir: &Path) -> Option<usize> {
    match read_active_print_status(state_dir) {
        ActivePrintStatus::Live(n) => Some(n),
        ActivePrintStatus::Missing
        | ActivePrintStatus::Unreadable
        | ActivePrintStatus::Corrupt
        | ActivePrintStatus::StaleOwner => None,
    }
}

/// Clears a stale `.setup-paused-service` marker when the background service itself starts up
/// cleanly, ensuring a marker left behind by a previously crashed `setup` never remains on disk
/// once the service is running again.
pub fn clear_stale_paused_marker_on_service_start(state_dir: &Path) -> bool {
    if !state_dir.join(SETUP_PAUSED_MARKER_FILE).exists() {
        return false;
    }
    let Ok(Some(_lock)) = SetupProcessLock::try_acquire(state_dir) else {
        return false;
    };
    if !is_paused_marker_stale(state_dir) {
        return false;
    }
    clear_paused_marker(state_dir).is_ok()
}

/// Writes `{state_dir}/.setup-paused-service` atomically before pausing the background service.
pub fn write_paused_marker(state_dir: &Path) -> Result<()> {
    private_acl::ensure_private_state_dir(state_dir)?;
    let identity = current_process_identity();
    let marker = SetupPausedMarker {
        pid: std::process::id(),
        start_time: identity.as_ref().map(|i| i.start_time),
        boot_id: identity.as_ref().and_then(|i| i.boot_id.clone()),
        paused_at: unix_now(),
    };
    let bytes = serde_json::to_vec_pretty(&marker).context("序列化暂停标记失败")?;
    private_acl::write_private_file_atomic(&state_dir.join(SETUP_PAUSED_MARKER_FILE), &bytes)
        .context("写入服务暂停标记失败")
}

/// Removes `{state_dir}/.setup-paused-service` after the background service is confirmed restored.
pub fn clear_paused_marker(state_dir: &Path) -> Result<()> {
    let path = state_dir.join(SETUP_PAUSED_MARKER_FILE);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).context("清理服务暂停标记失败"),
    }
}

/// Reads `{state_dir}/.setup-paused-service` if present and valid.
pub fn read_paused_marker(state_dir: &Path) -> Option<SetupPausedMarker> {
    let raw = fs::read_to_string(state_dir.join(SETUP_PAUSED_MARKER_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Returns `true` when `.setup-paused-service` exists and its creator process instance is no
/// longer alive (including OS PID reuse, reboot, or missing `start_time`).
pub fn is_paused_marker_stale(state_dir: &Path) -> bool {
    let path = state_dir.join(SETUP_PAUSED_MARKER_FILE);
    if !path.exists() {
        return false;
    }
    match read_paused_marker(state_dir) {
        Some(marker) => {
            !is_recorded_identity_alive(marker.pid, marker.start_time, marker.boot_id.as_deref())
        }
        // Unparseable marker left from partial failure: treat as stale so recovery restores service.
        None => true,
    }
}

/// Validates whether a service stop wait actually reached the stopped state before timing out.
///
/// Shared by both Linux (`systemctl stop`) and Windows (`SERVICE_CONTROL_STOP`) paths so stop
/// timeout failures are enforced identically and unit-tested cross-platform.
pub fn verify_stop_reached(reached_stopped: bool, timeout_secs: u64) -> Result<()> {
    if reached_stopped {
        Ok(())
    } else {
        bail!("停止后台服务超时（超过 {timeout_secs} 秒仍未退出）");
    }
}

/// Returns the current process's [`ProcessIdentity`] (`pid` + monotonic OS start time + optional
/// Linux `boot_id`).
pub fn current_process_identity() -> Option<ProcessIdentity> {
    match query_process_identity(std::process::id()) {
        ProcessQueryResult::Alive(id) => Some(id),
        ProcessQueryResult::Dead | ProcessQueryResult::AccessDenied => None,
    }
}

/// Parses Linux `/proc/{pid}/stat` into `(state_char, starttime_ticks)`, handling arbitrary
/// process names (`comm`) containing spaces and parentheses.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_linux_proc_stat(stat: &str) -> Option<(char, u64)> {
    let (_, after_comm) = stat.rsplit_once(')')?;
    let mut fields = after_comm.split_whitespace();
    let state = fields.next()?.chars().next()?;
    // Field 3 is `state` (already consumed at idx 0); field 22 (`starttime`) is 19 tokens later.
    let start_ticks = fields.nth(18)?.parse::<u64>().ok()?;
    Some((state, start_ticks))
}

/// Pure identity comparison deciding whether a recorded marker owner still matches a live process.
///
/// Rejects missing `start_time`, mismatched `start_time` (OS PID reuse), mismatched `boot_id`
/// (reboot), and dead PIDs.
pub(crate) fn check_identity_match(
    recorded: Option<&ProcessIdentity>,
    live: ProcessQueryResult,
    current_boot_id: Option<&str>,
) -> bool {
    let Some(rec) = recorded else {
        return false;
    };
    if let (Some(cur_boot), Some(rec_boot)) = (current_boot_id, rec.boot_id.as_deref())
        && cur_boot != rec_boot
    {
        return false;
    }
    match live {
        ProcessQueryResult::Alive(live_id) => {
            live_id.pid == rec.pid
                && live_id.start_time == rec.start_time
                && live_id.boot_id == rec.boot_id
        }
        ProcessQueryResult::Dead => false,
        // On Windows, an unprivileged caller opening an elevated setup process receives
        // `ERROR_ACCESS_DENIED`; treat as alive so unprivileged commands do not treat it as stale.
        ProcessQueryResult::AccessDenied => true,
    }
}

fn is_recorded_identity_alive(
    recorded_pid: u32,
    recorded_start_time: Option<u64>,
    recorded_boot_id: Option<&str>,
) -> bool {
    let recorded = recorded_start_time.map(|start_time| ProcessIdentity {
        pid: recorded_pid,
        start_time,
        boot_id: recorded_boot_id.map(str::to_owned),
    });
    let live = query_process_identity(recorded_pid);
    let boot = current_boot_id();
    check_identity_match(recorded.as_ref(), live, boot.as_deref())
}

fn current_boot_id() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

pub(crate) fn query_process_identity(pid: u32) -> ProcessQueryResult {
    if pid == 0 {
        return ProcessQueryResult::Dead;
    }
    #[cfg(target_os = "linux")]
    {
        if pid > i32::MAX as u32 {
            return ProcessQueryResult::Dead;
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return ProcessQueryResult::Dead;
        };
        let Some((state, start_time)) = parse_linux_proc_stat(&stat) else {
            return ProcessQueryResult::Dead;
        };
        if matches!(state, 'Z' | 'X' | 'x') {
            return ProcessQueryResult::Dead;
        }
        ProcessQueryResult::Alive(ProcessIdentity {
            pid,
            start_time,
            boot_id: current_boot_id(),
        })
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, ERROR_ACCESS_DENIED, FILETIME, GetLastError},
            System::Threading::{
                GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        };
        const STILL_ACTIVE: u32 = 259;
        // SAFETY: Read-only process query handle; closed immediately before returning.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
                ProcessQueryResult::AccessDenied
            } else {
                ProcessQueryResult::Dead
            };
        }
        let mut exit_code: u32 = 0;
        let exit_ok = unsafe { GetExitCodeProcess(handle, &raw mut exit_code) };
        if exit_ok == 0 || exit_code != STILL_ACTIVE {
            unsafe {
                CloseHandle(handle);
            }
            return ProcessQueryResult::Dead;
        }
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit_ft = creation;
        let mut kernel_ft = creation;
        let mut user_ft = creation;
        let times_ok = unsafe {
            GetProcessTimes(
                handle,
                &raw mut creation,
                &raw mut exit_ft,
                &raw mut kernel_ft,
                &raw mut user_ft,
            )
        };
        unsafe {
            CloseHandle(handle);
        }
        if times_ok == 0 {
            return ProcessQueryResult::Dead;
        }
        let start_time =
            (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
        ProcessQueryResult::Alive(ProcessIdentity {
            pid,
            start_time,
            boot_id: None,
        })
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = pid;
        ProcessQueryResult::Dead
    }
}

#[cfg(target_os = "linux")]
fn try_lock_exclusive_nonblocking(file: &File) -> Result<bool> {
    use std::os::fd::AsRawFd;
    let fd = file.as_raw_fd();
    loop {
        // SAFETY: `fd` is an open file descriptor owned by `file`.
        let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            return Ok(true);
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if err.raw_os_error() == Some(libc::EWOULDBLOCK)
            || err.kind() == std::io::ErrorKind::WouldBlock
        {
            return Ok(false);
        }
        return Err(err).context("获取引导独占锁失败");
    }
}

#[cfg(target_os = "linux")]
fn unlock_exclusive(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is an open file descriptor owned by `file`.
    let rc = unsafe { libc::flock(fd, libc::LOCK_UN) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error()).context("释放引导独占锁失败")
    }
}

#[cfg(windows)]
fn try_lock_exclusive_nonblocking(file: &File) -> Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{ERROR_LOCK_VIOLATION, GetLastError, HANDLE},
        Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx},
        System::IO::OVERLAPPED,
    };
    let handle = file.as_raw_handle() as HANDLE;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    // SAFETY: `handle` is an open file handle owned by `file`; `ov` is zero-initialized.
    let ok = unsafe {
        LockFileEx(
            handle,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            u32::MAX,
            u32::MAX,
            &mut ov,
        )
    };
    if ok != 0 {
        return Ok(true);
    }
    let code = unsafe { GetLastError() };
    if code == ERROR_LOCK_VIOLATION {
        return Ok(false);
    }
    bail!("获取引导独占锁失败（错误码 {code}）")
}

#[cfg(windows)]
fn unlock_exclusive(file: &File) -> Result<()> {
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
        bail!("释放引导独占锁失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn try_lock_exclusive_nonblocking(_file: &File) -> Result<bool> {
    Ok(true)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn unlock_exclusive(_file: &File) -> Result<()> {
    Ok(())
}

#[cfg(test)]
#[path = "runtime_status_tests.rs"]
mod tests;
