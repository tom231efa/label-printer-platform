//! Injectable terminal I/O and no-echo secret reading for `lp-agent setup`.
//!
//! Uses only Rust standard library (`std::io::IsTerminal`) plus existing platform dependencies
//! (`libc` termios/poll on Linux, `windows-sys` console mode/wait on Windows) and routes all screen
//! output through [`crate::console`] so Windows CP936/UTF-8 consoles never produce mojibake.
//! Reads check a shutdown watch receiver so Ctrl-C / SIGTERM / SIGHUP cancel prompts immediately
//! and allow [`super::setup_service::ServiceRestoreGuard`] to restore a paused service.

use crate::console::{write_stdout_line, write_stdout_prompt};
use anyhow::{Context, Result, bail};
#[cfg(not(target_os = "linux"))]
use std::io::BufRead;
use std::io::{self, IsTerminal};
use tokio::sync::watch;

/// Abstract terminal I/O for interactive setup, enabling deterministic testing without a TTY.
pub trait SetupIo {
    /// Returns `true` when stdin is attached to an interactive terminal.
    fn is_tty(&self) -> bool;

    /// Returns `true` when an external shutdown/interrupt signal (Ctrl-C / SIGTERM / SIGHUP)
    /// has been observed.
    fn is_cancelled(&self) -> bool {
        false
    }

    /// Writes a single line to the user's screen.
    fn write_line(&mut self, text: &str);

    /// Writes an inline prompt without a trailing newline.
    fn write_prompt(&mut self, text: &str);

    /// Reads one line of plain input (`Ok(None)` on EOF). Trailing CR/LF is stripped.
    fn read_line(&mut self) -> Result<Option<String>>;

    /// Reads one line of secret input without echoing characters (`Ok(None)` on EOF).
    fn read_secret(&mut self) -> Result<Option<String>>;
}

/// Real terminal I/O backed by stdin and [`crate::console`], observing `shutdown` for prompt
/// cancellation.
#[derive(Debug)]
pub struct TerminalSetupIo {
    shutdown: watch::Receiver<bool>,
}

impl Default for TerminalSetupIo {
    fn default() -> Self {
        let (_tx, rx) = watch::channel(false);
        Self { shutdown: rx }
    }
}

impl TerminalSetupIo {
    pub fn with_shutdown(shutdown: watch::Receiver<bool>) -> Self {
        Self { shutdown }
    }
}

impl SetupIo for TerminalSetupIo {
    fn is_tty(&self) -> bool {
        io::stdin().is_terminal()
    }

    fn is_cancelled(&self) -> bool {
        *self.shutdown.borrow()
    }

    fn write_line(&mut self, text: &str) {
        write_stdout_line(text, false);
    }

    fn write_prompt(&mut self, text: &str) {
        write_stdout_prompt(text);
    }

    fn read_line(&mut self) -> Result<Option<String>> {
        read_stdin_line_cancellable(&self.shutdown)
    }

    fn read_secret(&mut self) -> Result<Option<String>> {
        if !self.is_tty() {
            return read_stdin_line_cancellable(&self.shutdown);
        }
        let result = read_stdin_secret_tty(&self.shutdown);
        // Echo was suppressed so the user's Enter (or Ctrl-C) did not advance the terminal cursor.
        self.write_line("");
        result
    }
}

#[cfg(target_os = "linux")]
fn read_stdin_line_cancellable(shutdown: &watch::Receiver<bool>) -> Result<Option<String>> {
    use std::os::fd::AsRawFd;

    let fd = io::stdin().as_raw_fd();
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];

    loop {
        if *shutdown.borrow() {
            bail!("已取消配置");
        }
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` points to a valid single `pollfd` struct.
        let rc = unsafe { libc::poll(&raw mut pfd, 1, 50) };
        if rc == 0 {
            continue;
        }
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                if *shutdown.borrow() {
                    bail!("已取消配置");
                }
                continue;
            }
            return Err(err).context("读取输入失败");
        }
        if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0
            && (pfd.revents & libc::POLLIN) == 0
        {
            if *shutdown.borrow() {
                bail!("已取消配置");
            }
            break;
        }
        // SAFETY: `byte` is a valid 1-byte buffer on the stack and `fd` is stdin.
        let n = unsafe { libc::read(fd, byte.as_mut_ptr().cast(), 1) };
        if n == 0 {
            break;
        }
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                if *shutdown.borrow() {
                    bail!("已取消配置");
                }
                continue;
            }
            return Err(err).context("读取输入失败");
        }
        if byte[0] == b'\n' {
            break;
        }
        if raw.len() < 4096 {
            raw.push(byte[0]);
        }
    }

    if *shutdown.borrow() {
        bail!("已取消配置");
    }
    if raw.is_empty() {
        // Distinguish empty Enter (`\n`) from true EOF.
        if byte[0] != b'\n' {
            return Ok(None);
        }
    }
    while raw.last() == Some(&b'\r') {
        raw.pop();
    }
    let text = String::from_utf8(raw).context("输入包含无效字符")?;
    Ok(Some(text))
}

#[cfg(windows)]
fn read_stdin_line_cancellable(shutdown: &watch::Receiver<bool>) -> Result<Option<String>> {
    use windows_sys::Win32::{
        Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            Console::{GetStdHandle, STD_INPUT_HANDLE},
            Threading::WaitForSingleObject,
        },
    };

    if *shutdown.borrow() {
        bail!("已取消配置");
    }
    // Wait with short polling timeout when attached to an interactive console so shutdown
    // signals cancel promptly even before any key is pressed.
    if io::stdin().is_terminal() {
        // SAFETY: Standard Win32 handle lookup.
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            loop {
                if *shutdown.borrow() {
                    bail!("已取消配置");
                }
                // SAFETY: `handle` is the valid standard input handle.
                let wait = unsafe { WaitForSingleObject(handle, 50) };
                if wait == WAIT_TIMEOUT {
                    continue;
                }
                if wait == WAIT_OBJECT_0 {
                    break;
                }
                break;
            }
        }
    }
    if *shutdown.borrow() {
        bail!("已取消配置");
    }
    let res = read_stdin_line_blocking();
    if *shutdown.borrow() {
        bail!("已取消配置");
    }
    res
}

#[cfg(not(any(target_os = "linux", windows)))]
fn read_stdin_line_cancellable(shutdown: &watch::Receiver<bool>) -> Result<Option<String>> {
    if *shutdown.borrow() {
        bail!("已取消配置");
    }
    let res = read_stdin_line_blocking();
    if *shutdown.borrow() {
        bail!("已取消配置");
    }
    res
}

#[cfg(not(target_os = "linux"))]
fn read_stdin_line_blocking() -> Result<Option<String>> {
    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let mut buf = String::new();
    let n = handle.read_line(&mut buf).context("读取输入失败")?;
    if n == 0 {
        return Ok(None);
    }
    while buf.ends_with('\n') || buf.ends_with('\r') {
        buf.pop();
    }
    Ok(Some(buf))
}

#[cfg(target_os = "linux")]
fn read_stdin_secret_tty(shutdown: &watch::Receiver<bool>) -> Result<Option<String>> {
    use std::os::fd::AsRawFd;

    struct TermiosRestoreGuard {
        fd: libc::c_int,
        original: libc::termios,
    }

    impl Drop for TermiosRestoreGuard {
        fn drop(&mut self) {
            // SAFETY: `self.original` was obtained from `tcgetattr` on `self.fd`.
            unsafe {
                libc::tcsetattr(self.fd, libc::TCSANOW, &self.original);
            }
        }
    }

    let fd = io::stdin().as_raw_fd();
    let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: `fd` is stdin's raw fd and `original` points to valid uninitialized storage.
    if unsafe { libc::tcgetattr(fd, original.as_mut_ptr()) } != 0 {
        anyhow::bail!("无法关闭终端回显");
    }
    // SAFETY: `tcgetattr` succeeded and fully initialized `original`.
    let original = unsafe { original.assume_init() };
    let mut no_echo = original;
    no_echo.c_lflag &= !libc::ECHO;
    // SAFETY: `no_echo` is a valid termios struct derived from `original`.
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &no_echo) } != 0 {
        anyhow::bail!("无法关闭终端回显");
    }
    let _guard = TermiosRestoreGuard { fd, original };
    read_stdin_line_cancellable(shutdown)
}

#[cfg(windows)]
fn read_stdin_secret_tty(shutdown: &watch::Receiver<bool>) -> Result<Option<String>> {
    use windows_sys::Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
        System::Console::{
            ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        },
    };

    struct ConsoleModeRestoreGuard {
        handle: HANDLE,
        original_mode: u32,
    }

    impl Drop for ConsoleModeRestoreGuard {
        fn drop(&mut self) {
            // SAFETY: `self.handle` is a valid console input handle and `original_mode` came from `GetConsoleMode`.
            unsafe {
                SetConsoleMode(self.handle, self.original_mode);
            }
        }
    }

    // SAFETY: Standard Win32 handle lookup.
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        anyhow::bail!("无法获取控制台输入");
    }
    let mut original_mode: u32 = 0;
    // SAFETY: `handle` is valid and `original_mode` is a valid out pointer.
    if unsafe { GetConsoleMode(handle, &raw mut original_mode) } == 0 {
        anyhow::bail!("无法关闭终端回显");
    }
    let no_echo_mode = original_mode & !ENABLE_ECHO_INPUT;
    // SAFETY: Clearing `ENABLE_ECHO_INPUT` disables echo while keeping line input active.
    if unsafe { SetConsoleMode(handle, no_echo_mode) } == 0 {
        anyhow::bail!("无法关闭终端回显");
    }
    let _guard = ConsoleModeRestoreGuard {
        handle,
        original_mode,
    };
    read_stdin_line_cancellable(shutdown)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn read_stdin_secret_tty(shutdown: &watch::Receiver<bool>) -> Result<Option<String>> {
    read_stdin_line_cancellable(shutdown)
}
