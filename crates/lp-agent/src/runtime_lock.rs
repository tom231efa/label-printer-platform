//! Host-wide exclusive setup lock independent of `--state-dir`.
//!
//! Because background service control, USB/Bluetooth hardware scanning, and Wi-Fi Direct NIC
//! operations affect the whole host regardless of which `--state-dir` a `lp-agent setup`
//! invocation targets (for example `--no-service` using a user-local state directory while a
//! privileged setup targets `/var/lib/lp-agent` or `C:\ProgramData\lp-agent`), setup runs MUST
//! serialize at the machine level before touching services or hardware.
//!
//! OS mechanisms (following existing repository & OS conventions):
//! - **Linux**: Abstract Unix domain socket (`\0lp-agent/setup-host-lock`, Linux `unix(7)`),
//!   named from [`crate::service::SERVICE_NAME`]. Cross-UID, works across systemd `PrivateTmp`,
//!   immune to filesystem/symlink races, and automatically released by the kernel on crash or
//!   `SIGKILL`.
//! - **Windows**: Named kernel mutex `Global\lp-agent-setup-host-lock` via `CreateMutexW` +
//!   non-blocking `WaitForSingleObject(..., 0)`, matching the existing `Global\...` `CreateMutexW`
//!   convention in `crates/lp-agent/src/usb/windows.rs`. `ERROR_ACCESS_DENIED` is treated as
//!   contended (`Ok(None)`) so an unprivileged `--no-service` run fails closed when an elevated
//!   setup holds the host lock.
//! - **All OSes**: An atomic process-local flag prevents same-process/same-thread re-entrancy
//!   (notably Windows `CreateMutexW` is re-entrant on the owning thread).

use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};

/// Linux abstract Unix socket name (without leading NUL; derived from `SERVICE_NAME = "lp-agent"`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const LINUX_HOST_SETUP_LOCK_NAME: &str = "lp-agent/setup-host-lock";

/// Windows global kernel mutex name (derived from `SERVICE_NAME = "lp-agent"`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const WINDOWS_HOST_SETUP_MUTEX_NAME: &str = "Global\\lp-agent-setup-host-lock";

static IN_PROCESS_HOST_LOCK_HELD: AtomicBool = AtomicBool::new(false);

/// Machine-wide non-blocking exclusive lock held for the lifetime of a `lp-agent setup` run.
pub(crate) struct HostSetupLock {
    #[cfg(target_os = "linux")]
    _listener: std::os::unix::net::UnixListener,
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

// SAFETY: On Windows, the mutex is guarded by `IN_PROCESS_HOST_LOCK_HELD` so only one owner exists
// in-process; releasing/closing on Drop cleans up the kernel object handle safely.
#[cfg(windows)]
unsafe impl Send for HostSetupLock {}
#[cfg(windows)]
unsafe impl Sync for HostSetupLock {}

impl HostSetupLock {
    /// Attempts to acquire the machine-wide setup mutex without blocking.
    ///
    /// Returns `Ok(Some(lock))` when acquired, `Ok(None)` when another setup run on this host
    /// currently holds the lock, or `Err` on unexpected OS errors.
    pub(crate) fn try_acquire() -> Result<Option<Self>> {
        if IN_PROCESS_HOST_LOCK_HELD
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(None);
        }

        match acquire_os_host_lock() {
            Ok(Some(lock)) => Ok(Some(lock)),
            Ok(None) => {
                IN_PROCESS_HOST_LOCK_HELD.store(false, Ordering::Release);
                Ok(None)
            }
            Err(err) => {
                IN_PROCESS_HOST_LOCK_HELD.store(false, Ordering::Release);
                Err(err)
            }
        }
    }
}

impl Drop for HostSetupLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::ReleaseMutex};
            if !self.handle.is_null() {
                unsafe {
                    let _ = ReleaseMutex(self.handle);
                    CloseHandle(self.handle);
                }
            }
        }
        IN_PROCESS_HOST_LOCK_HELD.store(false, Ordering::Release);
    }
}

#[cfg(target_os = "linux")]
fn acquire_os_host_lock() -> Result<Option<HostSetupLock>> {
    use anyhow::Context;
    use std::os::{
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener},
    };

    let addr = SocketAddr::from_abstract_name(LINUX_HOST_SETUP_LOCK_NAME.as_bytes())
        .context("构造机器级引导互斥地址失败")?;
    match UnixListener::bind_addr(&addr) {
        Ok(listener) => Ok(Some(HostSetupLock {
            _listener: listener,
        })),
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => Ok(None),
        Err(err) => Err(err).context("获取机器级引导互斥锁失败"),
    }
}

#[cfg(windows)]
fn acquire_os_host_lock() -> Result<Option<HostSetupLock>> {
    use anyhow::bail;
    use std::ptr::null;
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, GetLastError, WAIT_ABANDONED, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        System::Threading::{CreateMutexW, WaitForSingleObject},
    };

    let wide: Vec<u16> = WINDOWS_HOST_SETUP_MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 string; `lpMutexAttributes` is null.
    let handle = unsafe { CreateMutexW(null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        let code = unsafe { GetLastError() };
        if code == ERROR_ACCESS_DENIED {
            return Ok(None);
        }
        bail!("获取机器级引导互斥锁失败（错误码 {code}）");
    }
    // SAFETY: `handle` is a valid mutex handle returned by `CreateMutexW`.
    let wait = unsafe { WaitForSingleObject(handle, 0) };
    if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
        Ok(Some(HostSetupLock { handle }))
    } else {
        let code = unsafe { GetLastError() };
        unsafe {
            CloseHandle(handle);
        }
        if wait == WAIT_TIMEOUT {
            Ok(None)
        } else {
            bail!("等待机器级引导互斥锁失败（状态 {wait}，错误码 {code}）");
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn acquire_os_host_lock() -> Result<Option<HostSetupLock>> {
    Ok(Some(HostSetupLock {}))
}
