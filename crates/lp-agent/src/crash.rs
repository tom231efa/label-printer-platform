//! Crash and abnormal-termination diagnostics written to `<state_dir>/agent.log`.
//!
//! Captures:
//! - Unhandled Rust panics on any thread (via `std::panic::set_hook`), logging thread name,
//!   source location (`file:line:col`), and redacted payload before chaining to the previous hook.
//! - Linux fatal synchronous signals (`SIGSEGV`, `SIGABRT`, `SIGBUS`, `SIGFPE`, `SIGILL`) using
//!   strictly async-signal-safe syscalls (`open`, `write`, `close`, `raise`) with zero heap
//!   allocation and zero locks, preserving default termination status and core dumps.
//! - Windows unhandled SEH exceptions (`SetUnhandledExceptionFilter`) and CRT `SIGABRT` aborts
//!   (which surface as `0x40000015` / `STATUS_FATAL_APP_EXIT`), writing exception code and address
//!   using stack buffers and direct Win32 `CreateFileW`/`WriteFile`/`FlushFileBuffers` without
//!   holding an open handle during normal execution.
//!
//! Limitations: cannot intercept uncatchable kernel terminations (`SIGKILL`, `TerminateProcess`,
//! OOM killer, power loss) or Windows `__fastfail` (`STATUS_STACK_BUFFER_OVERRUN`, `0xC0000409`).

use crate::logging::{LOG_FILE_NAME, LogLevel, format_log_line};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    panic::PanicHookInfo,
    path::{Path, PathBuf},
    sync::{Mutex, Once, OnceLock},
    time::SystemTime,
};

static CRASH_LOG_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static HANDLERS_INSTALLED: Once = Once::new();

fn path_slot() -> &'static Mutex<Option<PathBuf>> {
    CRASH_LOG_PATH.get_or_init(|| Mutex::new(None))
}

/// Registers `<state_dir>/agent.log` as the destination for crash and abnormal-exit records.
///
/// Does not hold an open file handle so Windows service ACL updates and log rotation are unaffected.
pub fn register_crash_log_dir(state_dir: &Path) {
    let log_path = state_dir.join(LOG_FILE_NAME);
    if let Ok(mut guard) = path_slot().lock() {
        *guard = Some(log_path.clone());
    }
    platform::store_path(&log_path);
}

/// Clears the registered crash log target (called before uninstall deletes `state_dir`).
pub fn clear_crash_log_dir() {
    if let Ok(mut guard) = path_slot().lock() {
        *guard = None;
    }
    platform::clear_path();
}

/// Installs process-wide panic and OS crash handlers once (idempotent).
pub fn install_crash_handlers() {
    HANDLERS_INSTALLED.call_once(|| {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let summary = format_panic_summary(info);
            append_registered_line(LogLevel::Error, "crash", &summary);
            prev_hook(info);
        }));
        platform::install_os_handlers();
    });
}

/// Best-effort single-line error append directly to `<state_dir>/agent.log` without holding a
/// persistent handle (used when fatal errors occur after the rolling file sink is closed).
pub fn append_direct_error(state_dir: &Path, module: &str, message: &str) {
    let path = state_dir.join(LOG_FILE_NAME);
    let line = format_log_line(SystemTime::now(), LogLevel::Error, module, message);
    let _ = append_bytes_no_symlink(&path, line.as_bytes());
}

/// Best-effort fatal error append to the currently registered crash log target (if any).
pub fn log_fatal_error(module: &str, message: &str) {
    append_registered_line(LogLevel::Error, module, message);
}

fn append_registered_line(level: LogLevel, module: &str, message: &str) {
    let line = format_log_line(SystemTime::now(), level, module, message);
    let path = path_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if let Some(path) = path {
        let _ = append_bytes_no_symlink(&path, line.as_bytes());
    }
}

fn append_bytes_no_symlink(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.exists()
    {
        return Ok(());
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Ok(());
    }
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(bytes)?;
    file.flush()
}

pub(crate) fn format_panic_summary(info: &PanicHookInfo<'_>) -> String {
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("unnamed");
    let location = info
        .location()
        .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
        .unwrap_or_else(|| "unknown".to_owned());
    let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
        *s
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.as_str()
    } else {
        "non-string panic payload"
    };
    format!("panic thread={thread_name} location={location} message={payload}")
}

#[cfg(target_os = "linux")]
mod platform {
    use std::{
        ffi::CString,
        os::unix::ffi::OsStrExt,
        path::Path,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    const MAX_PATH_BYTES: usize = 512;
    static PATH_READY: AtomicBool = AtomicBool::new(false);
    static PATH_LEN: AtomicUsize = AtomicUsize::new(0);
    static mut PATH_BUF: [u8; MAX_PATH_BYTES] = [0; MAX_PATH_BYTES];

    pub(super) fn store_path(path: &Path) {
        let bytes = path.as_os_str().as_bytes();
        if bytes.is_empty() || bytes.len() >= MAX_PATH_BYTES || bytes.contains(&0) {
            clear_path();
            return;
        }
        if CString::new(bytes).is_err() {
            clear_path();
            return;
        }
        PATH_READY.store(false, Ordering::Release);
        unsafe {
            let dst = std::ptr::addr_of_mut!(PATH_BUF).cast::<u8>();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            *dst.add(bytes.len()) = 0;
        }
        PATH_LEN.store(bytes.len(), Ordering::Release);
        PATH_READY.store(true, Ordering::Release);
    }

    pub(super) fn clear_path() {
        PATH_READY.store(false, Ordering::Release);
        PATH_LEN.store(0, Ordering::Release);
    }

    pub(super) fn install_os_handlers() {
        const FATAL_SIGNALS: &[libc::c_int] = &[
            libc::SIGSEGV,
            libc::SIGABRT,
            libc::SIGBUS,
            libc::SIGFPE,
            libc::SIGILL,
        ];
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = linux_signal_handler as *const () as usize;
            libc::sigemptyset(&mut action.sa_mask);
            action.sa_flags = libc::SA_RESETHAND | libc::SA_NODEFER;
            for &sig in FATAL_SIGNALS {
                let _ = libc::sigaction(sig, &action, std::ptr::null_mut());
            }
        }
    }

    extern "C" fn linux_signal_handler(sig: libc::c_int) {
        let mut msg = [0u8; 160];
        let len = format_signal_line(&mut msg, sig);
        unsafe {
            let _ = libc::write(libc::STDERR_FILENO, msg.as_ptr().cast(), len);
            if PATH_READY.load(Ordering::Acquire) && PATH_LEN.load(Ordering::Acquire) > 0 {
                let path_ptr = std::ptr::addr_of!(PATH_BUF).cast::<libc::c_char>();
                let fd = libc::open(
                    path_ptr,
                    libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT | libc::O_NOFOLLOW,
                    0o600,
                );
                if fd >= 0 {
                    let _ = libc::write(fd, msg.as_ptr().cast(), len);
                    let _ = libc::close(fd);
                }
            }
            let _ = libc::raise(sig);
        }
    }

    pub(super) fn format_signal_line(buf: &mut [u8; 160], sig: libc::c_int) -> usize {
        let name: &[u8] = match sig {
            libc::SIGSEGV => b"SIGSEGV",
            libc::SIGABRT => b"SIGABRT",
            libc::SIGBUS => b"SIGBUS",
            libc::SIGFPE => b"SIGFPE",
            libc::SIGILL => b"SIGILL",
            _ => b"UNKNOWN",
        };
        let mut w = super::StackWriter::new(buf);
        w.push_bytes(b"ERROR [crash] fatal signal=");
        w.push_i32(sig);
        w.push_bytes(b" (");
        w.push_bytes(name);
        w.push_bytes(b") pid=");
        w.push_i32(unsafe { libc::getpid() });
        w.push_bytes(b"\n");
        w.len()
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        os::windows::ffi::OsStrExt,
        path::Path,
        ptr::{null, null_mut},
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ,
            FILE_SHARE_WRITE, FlushFileBuffers, OPEN_ALWAYS, WriteFile,
        },
        System::Diagnostics::Debug::{
            EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
        },
    };

    const MAX_PATH_UNITS: usize = 520;
    const SIGABRT_WIN: i32 = 22;

    static PATH_READY: AtomicBool = AtomicBool::new(false);
    static PATH_LEN: AtomicUsize = AtomicUsize::new(0);
    static mut PATH_BUF: [u16; MAX_PATH_UNITS] = [0; MAX_PATH_UNITS];

    unsafe extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    }

    pub(super) fn store_path(path: &Path) {
        let units: Vec<u16> = path.as_os_str().encode_wide().collect();
        if units.is_empty() || units.len() >= MAX_PATH_UNITS || units.contains(&0) {
            clear_path();
            return;
        }
        PATH_READY.store(false, Ordering::Release);
        unsafe {
            let dst = std::ptr::addr_of_mut!(PATH_BUF).cast::<u16>();
            std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
            *dst.add(units.len()) = 0;
        }
        PATH_LEN.store(units.len(), Ordering::Release);
        PATH_READY.store(true, Ordering::Release);
    }

    pub(super) fn clear_path() {
        PATH_READY.store(false, Ordering::Release);
        PATH_LEN.store(0, Ordering::Release);
    }

    pub(super) fn install_os_handlers() {
        unsafe {
            SetUnhandledExceptionFilter(Some(windows_seh_filter));
            let _ = signal(SIGABRT_WIN, windows_sigabrt_handler);
        }
    }

    unsafe extern "system" fn windows_seh_filter(info: *const EXCEPTION_POINTERS) -> i32 {
        let (code, addr) = if !info.is_null() && unsafe { !(*info).ExceptionRecord.is_null() } {
            let rec = unsafe { &*(*info).ExceptionRecord };
            (rec.ExceptionCode as u32, rec.ExceptionAddress as usize)
        } else {
            (0u32, 0usize)
        };
        let mut msg = [0u8; 160];
        let mut w = super::StackWriter::new(&mut msg);
        w.push_bytes(b"ERROR [crash] unhandled windows exception code=0x");
        w.push_hex_u32(code);
        w.push_bytes(b" addr=0x");
        w.push_hex_usize(addr);
        w.push_bytes(b"\n");
        let len = w.len();
        write_win32_log(&msg[..len]);
        EXCEPTION_CONTINUE_SEARCH
    }

    extern "C" fn windows_sigabrt_handler(sig: i32) {
        let mut msg = [0u8; 160];
        let mut w = super::StackWriter::new(&mut msg);
        w.push_bytes(b"ERROR [crash] fatal abort signal=");
        w.push_i32(sig);
        w.push_bytes(b" (SIGABRT)\n");
        let len = w.len();
        write_win32_log(&msg[..len]);
    }

    fn write_win32_log(bytes: &[u8]) {
        if !PATH_READY.load(Ordering::Acquire) || PATH_LEN.load(Ordering::Acquire) == 0 {
            return;
        }
        unsafe {
            let path_ptr = std::ptr::addr_of!(PATH_BUF).cast::<u16>();
            let handle = CreateFileW(
                path_ptr,
                FILE_APPEND_DATA,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            );
            if handle != INVALID_HANDLE_VALUE {
                let mut written = 0u32;
                let _ = WriteFile(
                    handle,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                    &mut written,
                    null_mut(),
                );
                let _ = FlushFileBuffers(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use std::path::Path;
    pub(super) fn store_path(_path: &Path) {}
    pub(super) fn clear_path() {}
    pub(super) fn install_os_handlers() {}
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
struct StackWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
impl<'a> StackWriter<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn len(&self) -> usize {
        self.pos
    }

    fn push_bytes(&mut self, src: &[u8]) {
        let avail = self.buf.len().saturating_sub(self.pos);
        let n = avail.min(src.len());
        self.buf[self.pos..self.pos + n].copy_from_slice(&src[..n]);
        self.pos += n;
    }

    fn push_i32(&mut self, val: i32) {
        let mut tmp = [0u8; 16];
        let mut n = val as i64;
        if n < 0 {
            self.push_bytes(b"-");
            n = -n;
        }
        let mut idx = tmp.len();
        if n == 0 {
            self.push_bytes(b"0");
            return;
        }
        while n > 0 && idx > 0 {
            idx -= 1;
            tmp[idx] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        self.push_bytes(&tmp[idx..]);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn push_hex_u32(&mut self, val: u32) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut out = [0u8; 8];
        for (i, slot) in out.iter_mut().enumerate() {
            let shift = (7 - i) * 4;
            *slot = HEX[((val >> shift) & 0xF) as usize];
        }
        self.push_bytes(&out);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn push_hex_usize(&mut self, val: usize) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let digits = std::mem::size_of::<usize>() * 2;
        let mut out = [0u8; 16];
        for (i, slot) in out.iter_mut().take(digits).enumerate() {
            let shift = (digits - 1 - i) * 4;
            *slot = HEX[(val >> shift) & 0xF];
        }
        self.push_bytes(&out[..digits]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_error_appends_redacted_single_line_to_agent_log() {
        let dir = std::env::temp_dir().join(format!("lp-agent-crash-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let synthetic = format!("安装失败\n{} synthetic-value-0123456789", "Bearer");
        append_direct_error(&dir, "service", &synthetic);
        let text = fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap();
        assert!(text.contains("ERROR [service]"));
        assert!(text.contains("Bearer [REDACTED]"));
        assert!(!text.contains("synthetic-value"));
        assert_eq!(text.lines().count(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stack_writer_formats_numbers_and_hex_without_allocation() {
        let mut buf = [0u8; 128];
        let mut w = StackWriter::new(&mut buf);
        w.push_bytes(b"code=0x");
        w.push_hex_u32(0x4000_0015);
        w.push_bytes(b" sig=");
        w.push_i32(11);
        let len = w.len();
        let out = std::str::from_utf8(&buf[..len]).unwrap();
        assert_eq!(out, "code=0x40000015 sig=11");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_signal_formatter_renders_signal_name_and_pid() {
        let mut buf = [0u8; 160];
        let len = platform::format_signal_line(&mut buf, libc::SIGSEGV);
        let out = std::str::from_utf8(&buf[..len]).unwrap();
        assert!(out.starts_with("ERROR [crash] fatal signal=11 (SIGSEGV) pid="));
        assert!(out.ends_with('\n'));
    }

    #[test]
    fn register_and_clear_crash_log_dir_roundtrips() {
        let dir = std::env::temp_dir().join(format!("lp-agent-crash-reg-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        register_crash_log_dir(&dir);
        log_fatal_error("crash", "simulated fatal");
        let text = fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap();
        assert!(text.contains("ERROR [crash] simulated fatal"));
        clear_crash_log_dir();
        let _ = fs::remove_dir_all(&dir);
    }
}
