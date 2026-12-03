//! Cross-process advisory exclusive file lock guarding mutations to agent state files
//! (`selected_devices.json`, `wifi_secrets.json`, and `.setup_commit_journal.json`).
//!
//! Uses `flock(LOCK_EX)` on Linux and `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK)` on Windows so
//! concurrent `lp-agent setup`, background service refreshes, and credential RPCs serialize
//! cleanly without external crate dependencies.
//!
//! # Global Lock Ordering (Deadlock Prevention)
//!
//! Across the entire `lp-agent` crate, locks MUST always be acquired in strict ascending order:
//! 1. [`StateMutationLock`] (cross-process advisory file lock on `{state_dir}/.state_mutation.lock`)
//! 2. `SelectedDevicesStore::state` (`Mutex<SelectionInner>`)
//! 3. `WifiSecretStore::state` (`Mutex<SecretStoreState>`)
//!
//! Callers MUST NEVER acquire [`StateMutationLock`] (directly or via `recover_pending_commit`)
//! while holding any in-memory store mutex.

use crate::service::private_acl;
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

/// Legacy advisory lock file name kept for uninstall cleanup of older installations.
pub const SELECTED_DEVICES_LOCK_FILE: &str = ".selected_devices.lock";

/// Unified cross-process lock file under `state_dir` guarding selection, Wi-Fi secrets, and
/// atomic setup commit journal mutations.
pub const STATE_MUTATION_LOCK_FILE: &str = ".state_mutation.lock";

/// RAII exclusive cross-process lock token required by state read-modify-write and commit paths.
pub(crate) struct StateMutationLock {
    file: File,
    state_dir: PathBuf,
}

impl StateMutationLock {
    /// Acquires an exclusive cross-process lock on `{state_dir}/.state_mutation.lock`, blocking
    /// until any concurrent holder releases it.
    pub(crate) fn acquire(state_dir: &Path) -> Result<Self> {
        private_acl::ensure_private_state_dir(state_dir)?;
        let lock_path = state_dir.join(STATE_MUTATION_LOCK_FILE);
        if let Ok(meta) = fs::symlink_metadata(&lock_path) {
            ensure!(
                !meta.file_type().is_symlink() && meta.is_file(),
                "状态锁文件路径无效或为符号链接"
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
            .with_context(|| format!("打开状态锁文件失败: {}", lock_path.display()))?;
        let _ = private_acl::tighten_new_private_file(&lock_path, state_dir);

        lock_exclusive(&file)?;
        Ok(Self {
            file,
            state_dir: state_dir.to_path_buf(),
        })
    }

    #[allow(dead_code)]
    pub(crate) fn state_dir(&self) -> &Path {
        &self.state_dir
    }
}

impl Drop for StateMutationLock {
    fn drop(&mut self) {
        let _ = unlock_exclusive(&self.file);
    }
}

#[cfg(target_os = "linux")]
fn lock_exclusive(file: &File) -> Result<()> {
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
        return Err(err).context("获取状态文件独占锁失败");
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
        Err(std::io::Error::last_os_error()).context("释放状态文件独占锁失败")
    }
}

#[cfg(windows)]
fn lock_exclusive(file: &File) -> Result<()> {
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
        anyhow::bail!("获取状态文件独占锁失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(())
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
        anyhow::bail!("释放状态文件独占锁失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn lock_exclusive(_file: &File) -> Result<()> {
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn unlock_exclusive(_file: &File) -> Result<()> {
    Ok(())
}
