//! Standard-library rolling file logger for `lp-agent`.
//!
//! Writes single-line UTF-8 entries (`<UTC timestamp> <LEVEL> [<module>] <message>`) into
//! `<state_dir>/agent.log` with size-based rotation and a hard total size cap. Disk I/O errors
//! are swallowed so logging failures can never disrupt printing or platform connectivity.

use anyhow::{Context, Result, bail};
use std::{
    collections::VecDeque,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// Active log file name inside `state_dir`.
pub const LOG_FILE_NAME: &str = "agent.log";
/// Maximum size per log file before rotating (1 MiB).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Total retained log files including the active file (`agent.log`, `agent.log.1`, `agent.log.2`).
/// Total disk footprint is capped at `DEFAULT_MAX_FILES * DEFAULT_MAX_FILE_BYTES` (3 MiB).
pub const DEFAULT_MAX_FILES: usize = 3;
/// Default number of recent lines displayed by `lp-agent logs`.
pub const DEFAULT_LOG_VIEW_LINES: usize = 200;

const MAX_MESSAGE_BYTES: usize = 3584;

/// Severity level for structured agent log entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

impl LogLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN ",
            Self::Info => "INFO ",
            Self::Debug => "DEBUG",
        }
    }
}

struct FileSinkState {
    file: Option<File>,
    current_size: u64,
    disabled: bool,
}

/// Thread-safe size-rotating UTF-8 file logger with optional stderr mirroring.
pub struct RollingFileLogger {
    state_dir: PathBuf,
    max_file_bytes: u64,
    max_files: usize,
    also_stderr: bool,
    sink: Mutex<FileSinkState>,
}

impl RollingFileLogger {
    /// Creates a logger writing to `<state_dir>/agent.log` with the default 1 MiB × 3 cap.
    pub fn new(state_dir: impl Into<PathBuf>, also_stderr: bool) -> Self {
        Self::with_limits(
            state_dir,
            DEFAULT_MAX_FILE_BYTES,
            DEFAULT_MAX_FILES,
            also_stderr,
        )
    }

    /// Creates a logger with custom rotation thresholds (primarily for tests).
    pub fn with_limits(
        state_dir: impl Into<PathBuf>,
        max_file_bytes: u64,
        max_files: usize,
        also_stderr: bool,
    ) -> Self {
        Self {
            state_dir: state_dir.into(),
            max_file_bytes: max_file_bytes.max(64),
            max_files: max_files.max(1),
            also_stderr,
            sink: Mutex::new(FileSinkState {
                file: None,
                current_size: 0,
                disabled: false,
            }),
        }
    }

    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub fn active_path(&self) -> PathBuf {
        self.state_dir.join(LOG_FILE_NAME)
    }

    fn archive_path(&self, index: usize) -> PathBuf {
        self.state_dir.join(format!("{LOG_FILE_NAME}.{index}"))
    }

    /// Writes one formatted log entry. Never panics and never returns disk I/O errors.
    pub fn log(&self, level: LogLevel, module: &str, message: fmt::Arguments<'_>) {
        let raw_msg = format!("{message}");
        let formatted = format_log_line(SystemTime::now(), level, module, &raw_msg);

        if self.also_stderr {
            crate::console::write_stderr_line(formatted.trim_end_matches('\n'));
        }

        let Ok(mut guard) = self.sink.lock() else {
            return;
        };
        if guard.disabled {
            return;
        }
        let line_bytes = fit_line_to_limit(&formatted, self.max_file_bytes);
        let _ = self.write_line_locked(&mut guard, &line_bytes);
    }

    /// Flushes and closes the active file handle and stops reopening files inside `state_dir`.
    ///
    /// Called before uninstall deletes `state_dir` so Windows never fails with a sharing violation.
    pub fn close_file_sink(&self) {
        if let Ok(mut guard) = self.sink.lock() {
            if let Some(mut file) = guard.file.take() {
                let _ = file.flush();
            }
            guard.current_size = 0;
            guard.disabled = true;
        }
    }

    fn write_line_locked(&self, guard: &mut FileSinkState, line_bytes: &[u8]) -> io::Result<()> {
        if guard.file.is_none() {
            self.open_active_locked(guard)?;
        }

        let incoming = line_bytes.len() as u64;
        if guard.current_size > 0
            && guard.current_size.saturating_add(incoming) > self.max_file_bytes
        {
            self.rotate_locked(guard)?;
            self.open_active_locked(guard)?;
        }

        if let Some(file) = guard.file.as_mut() {
            if let Err(err) = file.write_all(line_bytes).and_then(|()| file.flush()) {
                guard.file = None;
                guard.current_size = 0;
                return Err(err);
            }
            guard.current_size = guard.current_size.saturating_add(incoming);
        }
        Ok(())
    }

    fn open_active_locked(&self, guard: &mut FileSinkState) -> io::Result<()> {
        ensure_log_dir(&self.state_dir)?;
        let active = self.active_path();
        if let Ok(meta) = fs::symlink_metadata(&active)
            && meta.file_type().is_symlink()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to write log through symlink",
            ));
        }
        let file = open_log_append(&active)?;
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        guard.file = Some(file);
        guard.current_size = len;
        Ok(())
    }

    fn rotate_locked(&self, guard: &mut FileSinkState) -> io::Result<()> {
        // Close handle before renaming (required on Windows).
        if let Some(mut file) = guard.file.take() {
            let _ = file.flush();
        }
        guard.current_size = 0;

        if self.max_files <= 1 {
            remove_if_exists(&self.active_path());
            return Ok(());
        }

        remove_if_exists(&self.archive_path(self.max_files - 1));
        for idx in (1..self.max_files - 1).rev() {
            let src = self.archive_path(idx);
            if src.exists() {
                let dst = self.archive_path(idx + 1);
                remove_if_exists(&dst);
                let _ = fs::rename(&src, &dst);
            }
        }
        let active = self.active_path();
        if active.exists() {
            let first = self.archive_path(1);
            remove_if_exists(&first);
            let _ = fs::rename(&active, &first);
        }
        Ok(())
    }
}

static LOGGER_ENABLED: AtomicBool = AtomicBool::new(false);
static GLOBAL_LOGGER: OnceLock<Mutex<Option<Arc<RollingFileLogger>>>> = OnceLock::new();

fn global_slot() -> &'static Mutex<Option<Arc<RollingFileLogger>>> {
    GLOBAL_LOGGER.get_or_init(|| Mutex::new(None))
}

/// Returns `true` when a global logger has been installed for this process.
pub fn is_enabled() -> bool {
    LOGGER_ENABLED.load(Ordering::Relaxed)
}

/// Initializes the global rolling file logger targeting `<state_dir>/agent.log`.
pub fn init_global_file_logger(
    state_dir: impl Into<PathBuf>,
    also_stderr: bool,
) -> Arc<RollingFileLogger> {
    let dir = state_dir.into();
    crate::crash::register_crash_log_dir(&dir);
    let logger = Arc::new(RollingFileLogger::new(dir, also_stderr));
    set_global_logger(Some(logger.clone()));
    logger
}

/// Replaces the global logger (returning any previous logger).
pub fn set_global_logger(logger: Option<Arc<RollingFileLogger>>) -> Option<Arc<RollingFileLogger>> {
    let mut guard = global_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let prev = guard.take();
    LOGGER_ENABLED.store(logger.is_some(), Ordering::Release);
    *guard = logger;
    prev
}

/// Flushes and closes the global file logger handle without disturbing stderr output.
pub fn close_file_sink() {
    let logger = global_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    if let Some(logger) = logger {
        logger.close_file_sink();
    }
}

/// Flushes and closes the global file logger handle only if it targets `state_dir`.
pub fn close_file_sink_for_dir(state_dir: &Path) {
    let logger = global_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    if let Some(logger) = logger
        && same_dir(logger.state_dir(), state_dir)
    {
        logger.close_file_sink();
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

/// RAII guard that flushes and closes its associated file sink when dropped.
pub struct FileSinkGuard(Arc<RollingFileLogger>);

impl FileSinkGuard {
    pub fn new(logger: Arc<RollingFileLogger>) -> Self {
        Self(logger)
    }
}

impl Drop for FileSinkGuard {
    fn drop(&mut self) {
        self.0.close_file_sink();
    }
}

/// Emits one entry to the active global logger (no-op if logging is not initialized).
pub fn emit(level: LogLevel, module: &str, message: fmt::Arguments<'_>) {
    if !is_enabled() {
        return;
    }
    let logger = global_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    if let Some(logger) = logger {
        logger.log(level, module, message);
    }
}

/// Returns all standard log file paths (`agent.log`, `agent.log.1`, `agent.log.2`) under `state_dir`.
pub fn log_file_paths(state_dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(DEFAULT_MAX_FILES);
    paths.push(state_dir.join(LOG_FILE_NAME));
    for idx in 1..DEFAULT_MAX_FILES {
        paths.push(state_dir.join(format!("{LOG_FILE_NAME}.{idx}")));
    }
    paths
}

/// Removes active and rotated log files under `state_dir` (best-effort, used during uninstall).
pub fn remove_log_files(state_dir: &Path) {
    for path in log_file_paths(state_dir) {
        remove_if_exists(&path);
    }
    if let Ok(entries) = fs::read_dir(state_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(name_str) = name.to_str()
                && parse_archive_index(name_str).is_some()
            {
                remove_if_exists(&entry.path());
            }
        }
    }
}

/// Read-only inspection of the most recent `max_lines` entries across rotated and active logs in
/// chronological order (oldest to newest). Never creates directories or modifies files.
pub fn read_recent_logs(state_dir: &Path, max_lines: usize) -> Result<Option<String>> {
    if max_lines == 0 {
        bail!("行数须为正整数");
    }
    let ordered = collect_existing_log_files_chronological(state_dir)?;
    if ordered.is_empty() {
        return Ok(None);
    }

    let mut ring: VecDeque<String> = VecDeque::with_capacity(max_lines.min(1024));
    for path in ordered {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                bail!("无权读取日志文件（请使用管理员权限运行）");
            }
            Err(err) => {
                return Err(err).with_context(|| format!("读取日志文件失败：{}", path.display()));
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        for line in text.lines() {
            if ring.len() == max_lines {
                ring.pop_front();
            }
            ring.push_back(line.to_owned());
        }
    }

    if ring.is_empty() {
        return Ok(None);
    }
    Ok(Some(ring.into_iter().collect::<Vec<_>>().join("\n")))
}

fn collect_existing_log_files_chronological(state_dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(state_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            bail!("无权读取日志目录（请使用管理员权限运行）");
        }
        Err(err) => {
            return Err(err).with_context(|| format!("读取日志目录失败：{}", state_dir.display()));
        }
    };

    let mut archives: Vec<(usize, PathBuf)> = Vec::new();
    let mut active: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str == LOG_FILE_NAME {
            active = Some(entry.path());
        } else if let Some(idx) = parse_archive_index(name_str) {
            archives.push((idx, entry.path()));
        }
    }

    // Oldest archive has the largest index (`agent.log.2` -> `agent.log.1` -> `agent.log`).
    archives.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut ordered: Vec<PathBuf> = archives.into_iter().map(|(_, p)| p).collect();
    if let Some(active) = active {
        ordered.push(active);
    }
    Ok(ordered)
}

fn parse_archive_index(file_name: &str) -> Option<usize> {
    let suffix = file_name.strip_prefix(LOG_FILE_NAME)?.strip_prefix('.')?;
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    suffix.parse::<usize>().ok().filter(|&n| n >= 1)
}

fn ensure_log_dir(dir: &Path) -> io::Result<()> {
    if dir.exists() {
        // Never widen permissions of an existing directory.
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn open_log_append(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

fn remove_if_exists(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Formats one single-line UTF-8 log entry with UTC timestamp, level, module, and redacted text.
pub(crate) fn format_log_line(
    time: SystemTime,
    level: LogLevel,
    module: &str,
    raw_message: &str,
) -> String {
    let ts = format_utc_timestamp(time);
    let clean_module = sanitize_single_line(module);
    let clean_msg = redact_sensitive_fragments(&sanitize_single_line(raw_message));
    let clipped = truncate_utf8(&clean_msg, MAX_MESSAGE_BYTES);
    format!("{ts} {} [{clean_module}] {clipped}\n", level.as_str())
}

/// Formats `SystemTime` as `YYYY-MM-DDTHH:MM:SS.mmmZ` using pure standard-library civil math.
pub(crate) fn format_utc_timestamp(time: SystemTime) -> String {
    let dur = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = dur.as_secs();
    let millis = dur.subsec_millis();
    let days = (total_secs / 86_400) as i64;
    let rem = total_secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

/// Converts days since 1970-01-01 to proleptic Gregorian `(year, month, day)`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day)
}

fn sanitize_single_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = false;
    for ch in input.chars() {
        if matches!(ch, '\r' | '\n' | '\t') || ch.is_control() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_owned()
}

/// Defense-in-depth redaction for secret header/key patterns if any upstream error string echoes them.
pub(crate) fn redact_sensitive_fragments(input: &str) -> String {
    let mut current = input.to_owned();
    for prefix in [
        "Bearer ",
        "bearer ",
        "X-Payload-Ticket:",
        "x-payload-ticket:",
        "pair_code=",
        "agent_token=",
        "payload_ticket=",
    ] {
        current = redact_after_prefix(&current, prefix);
    }
    current = redact_xml_tag_body(&current, "keyMaterial");
    for key in ["password", "psk", "passphrase"] {
        current = redact_secret_kv(&current, key);
    }
    current
}

fn redact_xml_tag_body(input: &str, tag_name: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let open_needle = format!("<{}", tag_name.to_ascii_lowercase());
    let close_needle = format!("</{}>", tag_name.to_ascii_lowercase());
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find(&open_needle) {
        let start = cursor + rel_start;
        let after_name = start + open_needle.len();
        let Some(next_byte) = input.as_bytes().get(after_name).copied() else {
            break;
        };
        if !matches!(next_byte, b'>' | b' ' | b'\t' | b'/') {
            out.push_str(&input[cursor..after_name]);
            cursor = after_name;
            continue;
        }
        let Some(rel_open_end) = input[after_name..].find('>') else {
            break;
        };
        let open_end = after_name + rel_open_end + 1;
        out.push_str(&input[cursor..open_end]);
        if input[..open_end].ends_with("/>") {
            cursor = open_end;
            continue;
        }
        out.push_str("[REDACTED]");
        if let Some(rel_close) = lower[open_end..].find(&close_needle) {
            let close_start = open_end + rel_close;
            let close_end = close_start + close_needle.len();
            out.push_str(&input[close_start..close_end]);
            cursor = close_end;
        } else {
            cursor = input.len();
            break;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn redact_secret_kv(input: &str, key: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let key_lower = key.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel_pos) = lower[cursor..].find(&key_lower) {
        let pos = cursor + rel_pos;
        let key_end = pos + key_lower.len();
        // Reject partial matches inside another identifier prefix such as `mykey` (allow `_` before
        // `password` like `wifi_password`, or a quote/punctuation/whitespace/start).
        let prev_ok = pos == 0 || {
            let prev = input.as_bytes()[pos - 1];
            !prev.is_ascii_alphanumeric()
        };
        if !prev_ok {
            out.push_str(&input[cursor..key_end]);
            cursor = key_end;
            continue;
        }

        // Handle JSON/quoted keys: `"password": "..."` or `'password': '...'`.
        let mut sep_idx = key_end;
        let is_quoted_key = pos > 0
            && matches!(input.as_bytes()[pos - 1], b'"' | b'\'')
            && input
                .as_bytes()
                .get(key_end)
                .is_some_and(|&b| b == input.as_bytes()[pos - 1]);
        if is_quoted_key {
            sep_idx += 1;
        }
        let rest_after_key = &input[sep_idx..];
        let ws_before_sep = rest_after_key.len() - rest_after_key.trim_start_matches(' ').len();
        let after_ws = &rest_after_key[ws_before_sep..];
        let Some(sep_char) = after_ws.as_bytes().first().copied() else {
            out.push_str(&input[cursor..key_end]);
            cursor = key_end;
            continue;
        };
        if !matches!(sep_char, b'=' | b':') {
            out.push_str(&input[cursor..key_end]);
            cursor = key_end;
            continue;
        }

        let after_sep = &after_ws[1..];
        let ws_after_sep = after_sep.len() - after_sep.trim_start_matches(' ').len();
        let val_start = sep_idx + ws_before_sep + 1 + ws_after_sep;
        let val_part = &input[val_start..];

        // Preserve explicit JSON `null` (`"password": null`) without distorting non-secret nulls.
        if is_quoted_key && val_part.starts_with("null") {
            let after_null = val_part.as_bytes().get(4).copied();
            if after_null.is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_') {
                out.push_str(&input[cursor..val_start + 4]);
                cursor = val_start + 4;
                continue;
            }
        }

        out.push_str(&input[cursor..val_start]);
        if let Some(quote @ (b'"' | b'\'')) = val_part.as_bytes().first().copied() {
            out.push(quote as char);
            out.push_str("[REDACTED]");
            let mut idx = 1usize;
            let bytes = val_part.as_bytes();
            let mut closed = false;
            while idx < bytes.len() {
                if bytes[idx] == b'\\' && idx + 1 < bytes.len() {
                    idx += 2;
                    continue;
                }
                if bytes[idx] == quote {
                    out.push(quote as char);
                    idx += 1;
                    closed = true;
                    break;
                }
                idx += 1;
            }
            cursor = if closed { val_start + idx } else { input.len() };
        } else {
            let end = val_part
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, ',' | ';' | '"' | '\'' | ')' | '}' | ']')
                })
                .unwrap_or(val_part.len());
            out.push_str("[REDACTED]");
            cursor = val_start + end;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn redact_after_prefix(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos + prefix.len()]);
        let after = &rest[pos + prefix.len()..];
        let trimmed_ws_len = after.len() - after.trim_start_matches(' ').len();
        out.push_str(&after[..trimmed_ws_len]);
        let val_part = &after[trimmed_ws_len..];
        let end = val_part
            .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '"' | '\'' | ')'))
            .unwrap_or(val_part.len());
        out.push_str("[REDACTED]");
        rest = &val_part[end..];
    }
    out.push_str(rest);
    out
}

fn truncate_utf8(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_owned();
    }
    let budget = max_bytes.saturating_sub(3);
    let mut end = budget.min(input.len());
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &input[..end])
}

fn fit_line_to_limit(formatted: &str, max_file_bytes: u64) -> Vec<u8> {
    let limit = usize::try_from(max_file_bytes).unwrap_or(usize::MAX);
    if formatted.len() <= limit {
        return formatted.as_bytes().to_vec();
    }
    let body = formatted.trim_end_matches('\n');
    let budget = limit.saturating_sub(1);
    let mut end = budget.min(body.len());
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    let mut bytes = body.as_bytes()[..end].to_vec();
    bytes.push(b'\n');
    bytes
}

#[macro_export]
#[doc(hidden)]
macro_rules! agent_error {
    ($module:expr, $($arg:tt)+) => {
        if $crate::logging::is_enabled() {
            $crate::logging::emit($crate::logging::LogLevel::Error, $module, format_args!($($arg)+));
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! agent_warn {
    ($module:expr, $($arg:tt)+) => {
        if $crate::logging::is_enabled() {
            $crate::logging::emit($crate::logging::LogLevel::Warn, $module, format_args!($($arg)+));
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! agent_info {
    ($module:expr, $($arg:tt)+) => {
        if $crate::logging::is_enabled() {
            $crate::logging::emit($crate::logging::LogLevel::Info, $module, format_args!($($arg)+));
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! agent_debug {
    ($module:expr, $($arg:tt)+) => {
        if $crate::logging::is_enabled() {
            $crate::logging::emit($crate::logging::LogLevel::Debug, $module, format_args!($($arg)+));
        }
    };
}

#[cfg(test)]
pub(crate) fn test_global_logger_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[cfg(test)]
#[path = "logging_tests.rs"]
mod tests;
