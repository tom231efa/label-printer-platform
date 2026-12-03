//! Cross-platform background service installation, uninstallation, and remote self-removal.

pub mod linux;
pub mod private_acl;
pub mod scm_state;
pub mod windows;
#[cfg(windows)]
mod windows_scm;

pub use scm_state::ServiceRunState;

use crate::{
    agent_info, agent_warn,
    client::{
        enroll_agent,
        transport::{normalize_server_url_async, parse_server_url_syntax},
    },
    logging::{self, FileSinkGuard},
    runtime_status::{
        RUNTIME_STATUS_FILE, SETUP_DRAINING_MARKER_FILE, SETUP_PAUSED_MARKER_FILE,
        SETUP_PROCESS_LOCK_FILE,
    },
    selection::{SELECTED_DEVICES_FILE, SELECTED_DEVICES_LOCK_FILE, STATE_MUTATION_LOCK_FILE},
    state::{StateStore, StoredCredentials},
    state_commit::SETUP_COMMIT_JOURNAL_FILE,
    wifi::{
        WifiDirectBackend, WifiError, WifiResult,
        secrets::WIFI_SECRETS_FILE,
        windows_ip::{
            WIFI_NIC_RESTORE_CORRUPT_INFIX, WIFI_NIC_RESTORE_FILE, WIFI_NIC_RESTORE_LOCK_FILE,
        },
    },
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

pub const SERVICE_NAME: &str = "lp-agent";
pub const SERVICE_DISPLAY_NAME: &str = "Label Printer Local Agent";
pub const SERVICE_DESCRIPTION: &str =
    "Label printer local agent service for USB, Bluetooth, and Wi-Fi Direct";
pub const UNINSTALL_TRIGGER_FILE: &str = ".uninstall-requested";
pub const PAIR_CODE_ENV: &str = "LP_AGENT_PAIR_CODE";

/// Declarative external command step inside an install/uninstall plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub ignore_failure: bool,
}

impl CommandSpec {
    pub fn new(
        program: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            ignore_failure: false,
        }
    }

    pub fn best_effort(
        program: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            ignore_failure: true,
            ..Self::new(program, args)
        }
    }
}

/// Declarative file write inside an install plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWriteSpec {
    pub path: PathBuf,
    pub content: String,
    pub mode: u32,
}

/// Abstracts OS command invocation so install/uninstall executors can be tested without touching host services.
pub trait CommandRunner {
    fn run(&self, spec: &CommandSpec) -> Result<()>;
}

/// Default process-spawning command runner used in production.
pub struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(&self, spec: &CommandSpec) -> Result<()> {
        let output = std::process::Command::new(&spec.program)
            .args(&spec.args)
            .output();
        match output {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) if spec.ignore_failure => {
                let _ = out;
                Ok(())
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                if stderr.is_empty() {
                    bail!("系统命令执行失败：{}", spec.program);
                }
                bail!("系统命令执行失败（{}）：{stderr}", spec.program);
            }
            Err(_) if spec.ignore_failure => Ok(()),
            Err(err) => Err(err).with_context(|| format!("无法启动系统命令：{}", spec.program)),
        }
    }
}

/// Options for `lp-agent install`.
#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub server: String,
    pub code: Option<String>,
    pub state_dir: PathBuf,
    pub ca_cert: Option<PathBuf>,
    pub allow_insecure_lan: bool,
}

/// Options for `lp-agent uninstall`.
#[derive(Debug, Clone)]
pub struct UninstallOptions {
    pub state_dir: PathBuf,
    pub from_service: bool,
}

/// Default system-level state directory used by background service install/uninstall.
pub fn default_service_state_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("LP_AGENT_STATE_DIR")
        && !explicit.trim().is_empty()
    {
        return PathBuf::from(explicit);
    }
    #[cfg(windows)]
    {
        windows::default_program_data_dir().join(SERVICE_NAME)
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/var/lib/lp-agent")
    }
}

/// Parses `--state-dir <path>` or `--state-dir=<path>` from a systemd `ExecStart` / `systemctl
/// show -p ExecStart --value` string or Windows SCM `lpBinaryPathName` command line.
pub fn parse_state_dir_from_service_cmdline(cmdline: &str) -> Option<PathBuf> {
    let trimmed = cmdline.trim();
    if trimmed.is_empty() {
        return None;
    }
    // `systemctl show -p ExecStart --value` emits `{ path=... ; argv[]=... ; ... }`.
    let raw_args = if let Some((_, rest)) = trimmed.split_once("argv[]=") {
        rest.split(';').next().unwrap_or(rest).trim()
    } else if let Some(rest) = trimmed.strip_prefix("ExecStart=") {
        rest.trim()
            .trim_start_matches(['@', '-', '+', '!', ':'])
            .trim()
    } else {
        trimmed
    };

    let tokens = split_service_cmdline_tokens(raw_args);
    let mut iter = tokens.into_iter();
    while let Some(tok) = iter.next() {
        if tok == "--state-dir" {
            let val = iter.next()?;
            let v = val.trim();
            return (!v.is_empty()).then(|| PathBuf::from(v));
        }
        if let Some(rest) = tok.strip_prefix("--state-dir=") {
            let v = rest.trim().trim_matches('"').trim_matches('\'');
            return (!v.is_empty()).then(|| PathBuf::from(v));
        }
    }
    None
}

fn split_service_cmdline_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in s.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
            }
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Resolves the actual state directory configured for the installed OS background service,
/// falling back to [`default_service_state_dir`] when the service is not installed or unreadable.
pub fn resolve_installed_service_state_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        linux::query_installed_service_state_dir().unwrap_or_else(default_service_state_dir)
    }
    #[cfg(windows)]
    {
        windows_scm::query_service_state_dir(SERVICE_NAME).unwrap_or_else(default_service_state_dir)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        default_service_state_dir()
    }
}

/// Positively resolves the actual state directory of a RUNNING installed OS background service,
/// failing closed if service configuration cannot be read (never silently guessing a directory
/// before stopping an active service).
pub fn resolve_running_service_state_dir() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        linux::query_installed_service_state_dir_checked()
    }
    #[cfg(windows)]
    {
        windows_scm::query_service_state_dir_checked(SERVICE_NAME)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Ok(default_service_state_dir())
    }
}

/// Returns `true` when the current process has administrator / root privileges.
pub fn is_privileged() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::current_euid().is_some_and(|euid| euid == 0)
    }
    #[cfg(windows)]
    {
        windows_scm::is_windows_admin()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        false
    }
}

/// Verifies administrator / root privileges and returns a concise error message if missing.
pub fn ensure_privileged(is_admin: bool) -> Result<()> {
    ensure!(is_admin, "请使用管理员权限运行");
    Ok(())
}

/// Returns `true` if existing credentials are already enrolled against the same normalized server.
pub fn should_skip_enroll(existing: Option<&StoredCredentials>, target_server: &Url) -> bool {
    let Some(creds) = existing else {
        return false;
    };
    let Ok(existing_url) = parse_server_url_syntax(&creds.server_url) else {
        return false;
    };
    existing_url.scheme() == target_server.scheme()
        && existing_url.host_str() == target_server.host_str()
        && existing_url.port_or_known_default() == target_server.port_or_known_default()
        && existing_url.path().trim_end_matches('/') == target_server.path().trim_end_matches('/')
}

/// Resolves the pair code from `--code` or `LP_AGENT_PAIR_CODE` without logging its value.
pub fn resolve_pair_code(cli_code: Option<&str>) -> Option<String> {
    if let Some(code) = cli_code
        && !code.trim().is_empty()
    {
        return Some(code.trim().to_owned());
    }
    std::env::var(PAIR_CODE_ENV)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// Installs (or idempotently upgrades) `lp-agent` as an auto-starting system background service.
pub async fn install_service(opts: InstallOptions) -> Result<String> {
    ensure_privileged(is_privileged())?;

    let normalized = normalize_server_url_async(&opts.server, opts.allow_insecure_lan).await?;
    let _log_guard = FileSinkGuard::new(logging::init_global_file_logger(&opts.state_dir, false));
    agent_info!(
        "service",
        "开始安装后台服务 version={} server={} state_dir={}",
        env!("CARGO_PKG_VERSION"),
        normalized,
        opts.state_dir.display()
    );
    let store = StateStore::new(&opts.state_dir);
    let existing = store.load_credentials().context("读取已有凭据失败")?;

    let enrolled_msg = if should_skip_enroll(existing.as_ref(), &normalized) {
        let id = existing
            .as_ref()
            .map(|c| c.agent_id.as_str())
            .unwrap_or("已登记");
        agent_info!("enroll", "沿用已有登记 server={normalized} agent_id={id}");
        format!("沿用已有登记（{id}）")
    } else {
        let code = resolve_pair_code(opts.code.as_deref()).context("请指定配对码")?;
        let creds = enroll_agent(
            normalized.as_str(),
            &code,
            opts.ca_cert.as_deref(),
            opts.allow_insecure_lan,
            &store,
        )
        .await?;
        format!("登记完成（{}）", creds.agent_id)
    };

    install_and_start_system_service(&opts.state_dir)?;
    Ok(format!("安装完成，{enrolled_msg}，后台服务已启动"))
}

/// Installs (or idempotently updates) the OS background service using files already prepared under
/// `state_dir`, fixing directory ownership/ACLs and starting or restarting the service.
pub fn install_and_start_system_service(state_dir: &Path) -> Result<()> {
    ensure_privileged(is_privileged())?;
    let current_exe = std::env::current_exe().context("无法获取当前程序路径")?;
    // Close log file handle before fixing ACL/ownership and launching the background service.
    logging::close_file_sink_for_dir(state_dir);

    #[cfg(target_os = "linux")]
    {
        let paths = linux::LinuxPaths::system(state_dir);
        let plan = linux::build_system_install_plan(&paths, &current_exe);
        if let Err(err) = linux::execute_install_plan(&plan, &SystemCommandRunner) {
            crate::crash::append_direct_error(
                state_dir,
                "service",
                &format!("安装后台服务失败 reason={err}"),
            );
            return Err(err);
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let paths = windows::WindowsPaths::system(state_dir);
        let already_installed = windows_scm::service_exists(SERVICE_NAME);
        let plan = windows::build_install_plan(&paths, &current_exe, already_installed);
        if let Err(err) = windows_scm::execute_install(&plan) {
            crate::crash::append_direct_error(
                state_dir,
                "service",
                &format!("安装后台服务失败 reason={err}"),
            );
            return Err(err);
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (current_exe, state_dir);
        bail!("当前系统暂不支持安装后台服务");
    }
}

/// Queries the OS background service tri-state runtime status (`Running`, `StopPending`, `Stopped`).
/// Query failures return `Err` rather than silently reporting `Stopped`.
pub fn query_system_service_state() -> Result<ServiceRunState> {
    #[cfg(target_os = "linux")]
    {
        let out = std::process::Command::new("systemctl")
            .args(["is-active", linux::LINUX_SERVICE_UNIT_NAME])
            .output()
            .context("查询系统服务状态失败")?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        scm_state::parse_systemd_active_state(&stdout, out.status.code())
    }
    #[cfg(windows)]
    {
        windows_scm::query_service_state(SERVICE_NAME)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Ok(ServiceRunState::Stopped)
    }
}

/// Returns `true` when the OS background service is currently active or stopping.
pub fn is_system_service_running() -> Result<bool> {
    Ok(query_system_service_state()?.is_active_or_stopping())
}

/// Stops the running OS background service if active/stopping and confirms it reaches `Stopped`
/// within a single 30-second deadline measured from BEFORE issuing the stop command.
/// Returns `true` when the service was active/stopping and stopped cleanly.
pub fn stop_running_system_service() -> Result<bool> {
    #[cfg(target_os = "linux")]
    {
        const STOP_TIMEOUT_SECS: u64 = 30;
        scm_state::stop_service_with_deadline(
            Duration::from_secs(STOP_TIMEOUT_SECS),
            Duration::from_millis(200),
            query_system_service_state,
            || {
                SystemCommandRunner.run(&CommandSpec::new(
                    "systemctl",
                    ["stop", "--no-block", linux::LINUX_SERVICE_UNIT_NAME],
                ))
            },
            std::thread::sleep,
        )
    }
    #[cfg(windows)]
    {
        windows_scm::stop_service_by_name(SERVICE_NAME)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Ok(false)
    }
}

/// Starts an already-installed OS background service (used to restore a paused service on abort).
pub fn start_existing_system_service() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        SystemCommandRunner.run(&CommandSpec::new(
            "systemctl",
            ["start", linux::LINUX_SERVICE_UNIT_NAME],
        ))
    }
    #[cfg(windows)]
    {
        windows_scm::start_service_by_name(SERVICE_NAME)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Ok(())
    }
}

/// Stops and removes the background service, udev rules (Linux), program files, credentials, and state.
pub fn uninstall_service(opts: UninstallOptions) -> Result<String> {
    ensure_privileged(is_privileged())?;
    agent_info!(
        "uninstall",
        "开始执行本地卸载 state_dir={} from_service={}",
        opts.state_dir.display(),
        opts.from_service
    );
    logging::close_file_sink_for_dir(&opts.state_dir);
    crate::crash::clear_crash_log_dir();

    #[cfg(target_os = "linux")]
    {
        let _ = opts.from_service;
        let paths = linux::LinuxPaths::system(&opts.state_dir);
        let plan = linux::build_uninstall_plan(&paths);
        linux::execute_uninstall_plan_with_cleanup(&plan, &SystemCommandRunner, |state_dir| {
            recover_wifi_and_clear_local_state(state_dir).is_err()
        })?;
        Ok("卸载完成".into())
    }
    #[cfg(windows)]
    {
        let paths = windows::WindowsPaths::system(&opts.state_dir);
        let plan = windows::build_uninstall_plan(&paths, opts.from_service);
        windows_scm::execute_uninstall(&plan)?;
        Ok("卸载完成".into())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = opts;
        bail!("当前系统暂不支持卸载后台服务");
    }
}

/// Performs local cleanup and triggers OS service removal after receiving `agent.uninstall`
/// or `agent_removed` from the platform.
pub fn uninstall_from_running_agent(state_dir: &Path, running_as_service: bool) -> Result<()> {
    agent_info!(
        "uninstall",
        "开始执行远程卸载 state_dir={} from_service={running_as_service}",
        state_dir.display()
    );
    // Disconnect and restore any isolated Wi-Fi Direct NIC before deleting local state files,
    // then wipe credentials, write journal, Wi-Fi secrets, and logs one by one so the agent can
    // never reconnect even if subsequent privileged cleanup fails or is deferred.
    let preserve_wifi_restore = recover_wifi_and_clear_local_state(state_dir).is_err();

    #[cfg(target_os = "linux")]
    {
        let _ = running_as_service;
        let paths = linux::LinuxPaths::system(state_dir);
        if is_privileged() {
            let plan = linux::build_uninstall_plan(&paths);
            linux::execute_uninstall_plan_with_cleanup(&plan, &SystemCommandRunner, |dir| {
                clear_local_state_files_with_options(dir, preserve_wifi_restore);
                preserve_wifi_restore
            })?;
            return Ok(());
        }
        if paths.uninstall_path_unit.exists() {
            fs::create_dir_all(state_dir).context("创建卸载触发目录失败")?;
            let trigger = state_dir.join(UNINSTALL_TRIGGER_FILE);
            fs::write(&trigger, b"uninstall\n").context("写入卸载触发标记失败")?;
            return Ok(());
        }
        if !preserve_wifi_restore {
            let _ = fs::remove_dir(state_dir);
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let paths = windows::WindowsPaths::system(state_dir);
        if is_privileged() {
            let plan = windows::build_uninstall_plan(&paths, running_as_service);
            windows_scm::execute_uninstall_after_local_cleanup(&plan, preserve_wifi_restore)?;
            return Ok(());
        }
        if !preserve_wifi_restore {
            let _ = fs::remove_dir(state_dir);
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = running_as_service;
        if !preserve_wifi_restore {
            let _ = fs::remove_dir(state_dir);
        }
        Ok(())
    }
}

/// Runs `lp-agent` under the Windows Service Control Manager (`--service`).
pub async fn run_windows_service(
    state_dir: PathBuf,
    ep0_recipient: lp_agent_proto::EpsonEp0Recipient,
    concurrency: crate::session::ConcurrencyOverrides,
) -> Result<String> {
    #[cfg(windows)]
    {
        windows_scm::run_as_service(state_dir, ep0_recipient, concurrency).await
    }
    #[cfg(not(windows))]
    {
        let _ = (state_dir, ep0_recipient, concurrency);
        bail!("仅 Windows 支持 --service 模式");
    }
}

const UNINSTALL_WIFI_RECOVERY_TIMEOUT: Duration = Duration::from_secs(15);

fn default_uninstall_wifi_backend(state_dir: &Path) -> std::sync::Arc<dyn WifiDirectBackend> {
    crate::wifi::default_wifi_backend_for_state_dir(state_dir)
}

pub(crate) async fn recover_wifi_leftover_status_via_pool(
    state_dir: &Path,
    backend: std::sync::Arc<dyn WifiDirectBackend>,
) -> crate::wifi::WifiCleanupStatus {
    let cfg = crate::wifi::uplink::WifiDirectConfig::load_effective(state_dir).unwrap_or_default();
    let uplink_hint = match StateStore::new(state_dir).load_credentials() {
        Ok(Some(creds)) => crate::wifi::uplink::derive_uplink_hint_for_server(&creds.server_url),
        _ => crate::wifi::UplinkHint::default(),
    };
    let pool = crate::wifi::pool::WifiConnectionPool::new(
        backend,
        std::sync::Arc::new(crate::wifi::secrets::WifiSecretStore::in_memory()),
        cfg,
        uplink_hint,
    );
    pool.try_recover_leftover_state_status().await
}

pub(crate) async fn recover_wifi_leftover_via_pool(
    state_dir: &Path,
    backend: std::sync::Arc<dyn WifiDirectBackend>,
) -> WifiResult<()> {
    recover_wifi_leftover_status_via_pool(state_dir, backend)
        .await
        .into_result()
}

fn run_wifi_recovery_blocking(
    state_dir: &Path,
    backend: std::sync::Arc<dyn WifiDirectBackend>,
) -> WifiResult<()> {
    let dir = state_dir.to_path_buf();
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|err| WifiError::Io(format!("创建卸载无线恢复运行时失败：{err}")))?;
                rt.block_on(async {
                    match tokio::time::timeout(
                        UNINSTALL_WIFI_RECOVERY_TIMEOUT,
                        recover_wifi_leftover_via_pool(&dir, backend),
                    )
                    .await
                    {
                        Ok(result) => result,
                        Err(_) => Err(WifiError::Timeout("卸载前恢复无线直连网卡超时".into())),
                    }
                })
            })
            .join()
            .unwrap_or_else(|_| Err(WifiError::Io("卸载无线恢复线程异常退出".into())))
    })
}

/// Disconnects and restores any leftover Wi-Fi Direct NIC state via [`WifiConnectionPool`]
/// before clearing local state files one by one.
pub(crate) fn recover_wifi_and_clear_local_state(state_dir: &Path) -> WifiResult<()> {
    let backend = default_uninstall_wifi_backend(state_dir);
    recover_wifi_and_clear_local_state_with(state_dir, backend)
}

/// Injectable variant of [`recover_wifi_and_clear_local_state`] for deterministic testing.
///
/// Always routes leftover recovery through [`WifiConnectionPool`] BEFORE removing local state
/// files. If recovery fails closed, credentials, logs, and Wi-Fi Direct passphrases are still
/// removed while `WIFI_NIC_RESTORE_FILE` is preserved.
pub(crate) fn recover_wifi_and_clear_local_state_with(
    state_dir: &Path,
    backend: std::sync::Arc<dyn WifiDirectBackend>,
) -> WifiResult<()> {
    let recovery_res = run_wifi_recovery_blocking(state_dir, backend);
    let preserve_wifi_restore = match &recovery_res {
        Ok(()) => {
            agent_info!("uninstall", "卸载前无线直连网卡恢复完成");
            false
        }
        Err(err) => {
            agent_warn!(
                "uninstall",
                "卸载前无线直连网卡恢复未完成，保留恢复快照待下次重试 reason={err}"
            );
            true
        }
    };
    clear_local_state_files_with_options(state_dir, preserve_wifi_restore);
    recovery_res
}

pub(crate) fn clear_local_state_files(state_dir: &Path) {
    clear_local_state_files_with_options(state_dir, false);
}

pub(crate) fn clear_local_state_files_with_options(state_dir: &Path, preserve_wifi_restore: bool) {
    // Close active log file handle first so Windows can delete log files and state_dir cleanly.
    logging::close_file_sink_for_dir(state_dir);
    let store = StateStore::new(state_dir);
    let creds_path = store.credentials_path();
    let journal_path = store.journal_path();

    let _ = fs::remove_file(&creds_path);
    let _ = fs::remove_file(&journal_path);
    let _ = fs::remove_file(state_dir.join(SELECTED_DEVICES_FILE));
    let _ = fs::remove_file(state_dir.join(SELECTED_DEVICES_LOCK_FILE));
    let _ = fs::remove_file(state_dir.join(STATE_MUTATION_LOCK_FILE));
    let _ = fs::remove_file(state_dir.join(SETUP_COMMIT_JOURNAL_FILE));
    let _ = fs::remove_file(state_dir.join(RUNTIME_STATUS_FILE));
    let _ = fs::remove_file(state_dir.join(SETUP_PAUSED_MARKER_FILE));
    let _ = fs::remove_file(state_dir.join(SETUP_PROCESS_LOCK_FILE));
    let _ = fs::remove_file(state_dir.join(SETUP_DRAINING_MARKER_FILE));
    let _ = fs::remove_file(state_dir.join(WIFI_SECRETS_FILE));
    if !preserve_wifi_restore {
        let _ = fs::remove_file(state_dir.join(WIFI_NIC_RESTORE_FILE));
        let _ = fs::remove_file(state_dir.join(WIFI_NIC_RESTORE_LOCK_FILE));
    }
    let _ = fs::remove_file(state_dir.join(UNINSTALL_TRIGGER_FILE));
    logging::remove_log_files(state_dir);

    let creds_name = creds_path.file_name().and_then(|n| n.to_str());
    let journal_name = journal_path.file_name().and_then(|n| n.to_str());
    remove_managed_auxiliary_files(state_dir, creds_name, journal_name, preserve_wifi_restore);
}

fn remove_managed_auxiliary_files(
    state_dir: &Path,
    creds_name: Option<&str>,
    journal_name: Option<&str>,
    preserve_wifi_restore: bool,
) {
    let Ok(entries) = fs::read_dir(state_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let is_creds_tmp = creds_name.is_some_and(|b| is_managed_auxiliary_file(name, b, false));
        let is_journal_tmp =
            journal_name.is_some_and(|b| is_managed_auxiliary_file(name, b, false));
        let is_selected_tmp = is_managed_auxiliary_file(name, SELECTED_DEVICES_FILE, true);
        let is_commit_journal_tmp =
            is_managed_auxiliary_file(name, SETUP_COMMIT_JOURNAL_FILE, false);
        let is_runtime_tmp = is_managed_auxiliary_file(name, RUNTIME_STATUS_FILE, false);
        let is_paused_tmp = is_managed_auxiliary_file(name, SETUP_PAUSED_MARKER_FILE, false);
        let is_draining_tmp = is_managed_auxiliary_file(name, SETUP_DRAINING_MARKER_FILE, false);
        let is_wifi_secrets_aux = is_managed_auxiliary_file(name, WIFI_SECRETS_FILE, true);
        let is_wifi_restore_aux =
            is_managed_auxiliary_file(name, WIFI_NIC_RESTORE_FILE, !preserve_wifi_restore);
        if is_creds_tmp
            || is_journal_tmp
            || is_selected_tmp
            || is_commit_journal_tmp
            || is_runtime_tmp
            || is_paused_tmp
            || is_draining_tmp
            || is_wifi_secrets_aux
            || is_wifi_restore_aux
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn is_managed_auxiliary_file(name: &str, base_name: &str, include_quarantine: bool) -> bool {
    if let Some(rest) = name.strip_prefix('.')
        && let Some(after_base) = rest.strip_prefix(base_name)
        && after_base.starts_with(".tmp-")
    {
        return true;
    }
    if include_quarantine
        && let Some(after_base) = name.strip_prefix(base_name)
        && (after_base.starts_with(WIFI_NIC_RESTORE_CORRUPT_INFIX)
            || after_base.starts_with(".corrupt-"))
    {
        return true;
    }
    false
}

pub(crate) fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
