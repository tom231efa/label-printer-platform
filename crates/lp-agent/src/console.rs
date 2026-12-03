//! Cross-platform console output helpers.
//!
//! `lp-agent` produces UTF-8 strings internally. On Windows, Rust's standard `stdout`/`stderr`
//! already writes UTF-16 via `WriteConsoleW` when attached to an interactive console window,
//! avoiding mojibake. However, when output is redirected or piped (for example in Windows
//! PowerShell 5.1 `$out = lp-agent.exe logs`, `lp-agent.exe logs > log.txt`, or `cmd.exe`
//! `lp-agent.exe logs | clip`), the receiving shell or tool decodes the stream using the active
//! console output code page (such as CP936 on Chinese Windows) unless switched to UTF-8 (65001).
//!
//! This module checks whether the target handle is redirected and, when a non-UTF-8 active console
//! output code page can faithfully represent the output text, transcodes via Win32
//! `WideCharToMultiByte` so Chinese text does not turn into mojibake.

use std::io::{self, Write};

#[cfg(any(windows, test))]
const CP_UTF8_CODEPAGE: u32 = 65001;

/// Pure decision helper determining whether redirected output should be transcoded to `output_cp`.
///
/// Returns `Some(cp)` when the handle is redirected, `output_cp` is a non-zero non-UTF-8 active
/// console code page, and UTF-8-on-disk preservation does not require raw UTF-8.
#[cfg(any(windows, test))]
pub(crate) fn select_redirect_codepage(
    is_console: bool,
    is_disk_file: bool,
    prefer_utf8_on_disk: bool,
    output_cp: u32,
) -> Option<u32> {
    if is_console {
        return None;
    }
    if is_disk_file && prefer_utf8_on_disk {
        return None;
    }
    if output_cp == 0 || output_cp == CP_UTF8_CODEPAGE {
        return None;
    }
    Some(output_cp)
}

/// Checks whether enough non-ASCII UTF-16 units survived a round-trip through a target code page
/// to justify writing in that code page instead of UTF-8.
///
/// Prevents turning Chinese output into `????` on single-byte Western code pages (e.g. CP437),
/// while allowing CJK code pages (e.g. CP936/GBK, CP54936/GB18030) to encode Chinese cleanly even
/// if an unrelated rare symbol cannot be mapped.
#[cfg(any(windows, test))]
pub(crate) fn roundtrip_preserves_text(original_utf16: &[u16], roundtrip_utf16: &[u16]) -> bool {
    let mut non_ascii_total: usize = 0;
    let mut non_ascii_preserved: usize = 0;
    for (idx, &unit) in original_utf16.iter().enumerate() {
        if unit > 0x7F {
            non_ascii_total += 1;
            if roundtrip_utf16.get(idx).copied() == Some(unit) {
                non_ascii_preserved += 1;
            }
        }
    }
    if non_ascii_total == 0 {
        return true;
    }
    non_ascii_preserved * 10 >= non_ascii_total * 9
}

/// Writes `text` followed by a newline to `stdout`, adapting redirected encoding on Windows.
pub fn write_stdout_line(text: &str, prefer_utf8_on_disk: bool) {
    let mut line = String::with_capacity(text.len() + 1);
    line.push_str(text);
    line.push('\n');
    write_stream(StreamKind::Stdout, &line, prefer_utf8_on_disk);
}

/// Writes an inline prompt without a trailing newline to `stdout`, adapting encoding on Windows.
pub fn write_stdout_prompt(text: &str) {
    write_stream(StreamKind::Stdout, text, false);
}

/// Writes `text` followed by a newline to `stderr`, adapting redirected encoding on Windows.
pub fn write_stderr_line(text: &str) {
    let mut line = String::with_capacity(text.len() + 1);
    line.push_str(text);
    line.push('\n');
    write_stream(StreamKind::Stderr, &line, false);
}

#[derive(Clone, Copy)]
enum StreamKind {
    Stdout,
    Stderr,
}

#[cfg(not(windows))]
fn write_stream(kind: StreamKind, text: &str, _prefer_utf8_on_disk: bool) {
    match kind {
        StreamKind::Stdout => {
            let mut out = io::stdout().lock();
            let _ = out.write_all(text.as_bytes());
            let _ = out.flush();
        }
        StreamKind::Stderr => {
            let mut err = io::stderr().lock();
            let _ = err.write_all(text.as_bytes());
            let _ = err.flush();
        }
    }
}

#[cfg(windows)]
fn write_stream(kind: StreamKind, text: &str, prefer_utf8_on_disk: bool) {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Globalization::{MultiByteToWideChar, WideCharToMultiByte},
        Storage::FileSystem::{FILE_TYPE_DISK, GetFileType},
        System::Console::{
            GetConsoleMode, GetConsoleOutputCP, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        },
    };

    let std_id = match kind {
        StreamKind::Stdout => STD_OUTPUT_HANDLE,
        StreamKind::Stderr => STD_ERROR_HANDLE,
    };
    let handle = unsafe { GetStdHandle(std_id) };
    let (is_console, is_disk_file) = if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        (false, false)
    } else {
        let mut mode: u32 = 0;
        let console = unsafe { GetConsoleMode(handle, &raw mut mode) } != 0;
        let disk = !console && unsafe { GetFileType(handle) } == FILE_TYPE_DISK;
        (console, disk)
    };
    let output_cp = unsafe { GetConsoleOutputCP() };

    let encoded =
        select_redirect_codepage(is_console, is_disk_file, prefer_utf8_on_disk, output_cp)
            .and_then(|cp| transcode_for_codepage(text, cp));

    let bytes = encoded.as_deref().unwrap_or(text.as_bytes());
    match kind {
        StreamKind::Stdout => {
            let mut out = io::stdout().lock();
            let _ = out.write_all(bytes);
            let _ = out.flush();
        }
        StreamKind::Stderr => {
            let mut err = io::stderr().lock();
            let _ = err.write_all(bytes);
            let _ = err.flush();
        }
    }

    fn transcode_for_codepage(text: &str, cp: u32) -> Option<Vec<u8>> {
        if text.is_empty() {
            return Some(Vec::new());
        }
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let src_len = i32::try_from(utf16.len()).ok()?;
        let needed = unsafe {
            WideCharToMultiByte(
                cp,
                0,
                utf16.as_ptr(),
                src_len,
                null_mut(),
                0,
                null(),
                null_mut(),
            )
        };
        if needed <= 0 {
            return None;
        }
        let mut mb = vec![0u8; needed as usize];
        let written = unsafe {
            WideCharToMultiByte(
                cp,
                0,
                utf16.as_ptr(),
                src_len,
                mb.as_mut_ptr(),
                needed,
                null(),
                null_mut(),
            )
        };
        if written <= 0 {
            return None;
        }
        mb.truncate(written as usize);

        let rt_len = unsafe { MultiByteToWideChar(cp, 0, mb.as_ptr(), written, null_mut(), 0) };
        if rt_len <= 0 {
            return None;
        }
        let mut rt = vec![0u16; rt_len as usize];
        let rt_written =
            unsafe { MultiByteToWideChar(cp, 0, mb.as_ptr(), written, rt.as_mut_ptr(), rt_len) };
        if rt_written <= 0 {
            return None;
        }
        rt.truncate(rt_written as usize);

        roundtrip_preserves_text(&utf16, &rt).then_some(mb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_redirect_codepage_handles_console_pipe_disk_and_utf8() {
        // Interactive console always uses Rust's native WriteConsoleW (no transcoding).
        assert_eq!(select_redirect_codepage(true, false, false, 936), None);
        // UTF-8 code page or detached/no-console session stays UTF-8.
        assert_eq!(select_redirect_codepage(false, false, false, 65001), None);
        assert_eq!(select_redirect_codepage(false, false, false, 0), None);
        // Pipe on CP936 (PowerShell 5.1 redirect/capture, cmd pipe) transcodes to 936.
        assert_eq!(
            select_redirect_codepage(false, false, false, 936),
            Some(936)
        );
        assert_eq!(select_redirect_codepage(false, false, true, 936), Some(936));
        // Disk file preserves UTF-8 for JSON, transcodes plain text on CP936.
        assert_eq!(select_redirect_codepage(false, true, true, 936), None);
        assert_eq!(select_redirect_codepage(false, true, false, 936), Some(936));
    }

    #[test]
    fn roundtrip_check_accepts_cjk_lossless_and_rejects_question_mark_corruption() {
        let orig: Vec<u16> = "2026-11-30 代理启动成功".encode_utf16().collect();
        assert!(roundtrip_preserves_text(&orig, &orig));

        let corrupted: Vec<u16> = "2026-11-30 ??????".encode_utf16().collect();
        assert!(!roundtrip_preserves_text(&orig, &corrupted));

        let ascii: Vec<u16> = "lp-agent 0.1.0".encode_utf16().collect();
        assert!(roundtrip_preserves_text(&ascii, &ascii));
    }
}
