//! Background service contention control and crash-recovery markers for `lp-agent setup`.
//!
//! When `lp-agent setup` is re-run on a host where the background service is already running, USB
//! printers are exclusively claimed by the daemon. [`ServiceRestoreGuard`] persists a recovery
//! marker (`.setup-paused-service`) before pausing the service, restores it explicitly on cancel or
//! error (surfacing restore failures as explicit errors), and removes the marker only once the
//! service is confirmed running again.

use crate::{
    agent_error, agent_info, agent_warn,
    cli::setup_io::SetupIo,
    runtime_status::{
        self, ActivePrintStatus, SETUP_PAUSED_MARKER_FILE, SetupDrainGuard, SetupProcessLock,
        clear_paused_marker, is_paused_marker_stale, write_paused_marker,
    },
    service::{
        ServiceRunState, ensure_privileged, install_and_start_system_service, is_privileged,
        is_system_service_running, query_system_service_state, start_existing_system_service,
        stop_running_system_service,
    },
};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// Abstracts OS service lifecycle calls during `lp-agent setup` for deterministic unit testing.
pub trait SetupServiceController {
    /// Checks administrator / root privileges before prompting for credentials.
    fn ensure_privileged(&self) -> Result<()>;

    /// Returns `true` when the background service is currently running or stopping.
    fn is_running(&self) -> Result<bool>;

    /// Returns tri-state runtime status (`Running`, `StopPending`, `Stopped`).
    /// Implementations that distinguish `StopPending` override this so pause-marker cleanup
    /// never clears a marker while the service is still shutting down.
    fn service_state(&self) -> Result<ServiceRunState> {
        if self.is_running()? {
            Ok(ServiceRunState::Running)
        } else {
            Ok(ServiceRunState::Stopped)
        }
    }

    /// Stops the background service if currently running/stopping and confirms it has stopped;
    /// returns `true` when it was active.
    fn stop_if_running(&self) -> Result<bool>;

    /// Starts an already-installed background service (used to restore a paused service on abort).
    fn start_existing(&self) -> Result<()>;

    /// Installs or updates the background service (fixing permissions/ACLs) and starts/restarts it.
    fn install_and_start(&self, state_dir: &Path) -> Result<()>;

    /// Returns the state directory currently configured for the installed OS background service,
    /// when known, so draining/pause markers and active-print checks target the live service even
    /// when `lp-agent setup --no-service` uses a different `--state-dir`.
    fn service_state_dir(&self) -> Option<PathBuf> {
        None
    }

    /// Positively resolves the state directory of an actively running background service before
    /// attempting to drain or stop it. Returns `Err` when the directory cannot be confirmed.
    fn resolve_running_service_state_dir(&self, fallback_dir: &Path) -> Result<PathBuf> {
        Ok(self
            .service_state_dir()
            .unwrap_or_else(|| fallback_dir.to_path_buf()))
    }
}

/// Production service controller targeting systemd (Linux) or Windows SCM.
#[derive(Debug, Default)]
pub struct SystemSetupServiceController;

impl SetupServiceController for SystemSetupServiceController {
    fn ensure_privileged(&self) -> Result<()> {
        ensure_privileged(is_privileged())
    }

    fn is_running(&self) -> Result<bool> {
        is_system_service_running()
    }

    fn service_state(&self) -> Result<ServiceRunState> {
        query_system_service_state()
    }

    fn stop_if_running(&self) -> Result<bool> {
        stop_running_system_service()
    }

    fn start_existing(&self) -> Result<()> {
        start_existing_system_service()
    }

    fn install_and_start(&self, state_dir: &Path) -> Result<()> {
        install_and_start_system_service(state_dir)
    }

    fn service_state_dir(&self) -> Option<PathBuf> {
        Some(crate::service::resolve_installed_service_state_dir())
    }

    fn resolve_running_service_state_dir(&self, _fallback_dir: &Path) -> Result<PathBuf> {
        crate::service::resolve_running_service_state_dir()
    }
}

/// Checks for a stale `.setup-paused-service` marker left behind by a previously killed/crashed
/// `lp-agent setup` process and automatically restarts the background service before clearing it.
///
/// Acquires [`SetupProcessLock`] before touching the service or marker so an active `setup` run
/// is never disturbed.
pub fn recover_stale_paused_service(
    state_dir: &Path,
    ctrl: &dyn SetupServiceController,
) -> Result<bool> {
    if !state_dir.join(SETUP_PAUSED_MARKER_FILE).exists() {
        return Ok(false);
    }
    let Some(lock) = SetupProcessLock::try_acquire(state_dir)? else {
        return Ok(false);
    };
    recover_stale_paused_service_locked(state_dir, ctrl, &lock)
}

/// Recovers a stale `.setup-paused-service` marker while the caller already holds
/// [`SetupProcessLock`].
pub fn recover_stale_paused_service_locked(
    state_dir: &Path,
    ctrl: &dyn SetupServiceController,
    _lock: &SetupProcessLock,
) -> Result<bool> {
    if !is_paused_marker_stale(state_dir) {
        return Ok(false);
    }
    agent_warn!(
        "setup",
        "检测到上次异常中断遗留的服务暂停标记，正在自动恢复后台服务"
    );
    match ctrl.service_state()? {
        ServiceRunState::Running => {}
        ServiceRunState::Stopped => {
            ctrl.start_existing()?;
        }
        ServiceRunState::StopPending => {
            bail!("后台服务正在停止，稍后重试");
        }
    }
    let _ = clear_paused_marker(state_dir);
    agent_info!("setup", "已自动恢复异常中断前暂停的后台服务");
    Ok(true)
}

/// RAII + explicit restoration guard for a paused background service during `lp-agent setup`.
pub struct ServiceRestoreGuard<'a> {
    ctrl: &'a dyn SetupServiceController,
    state_dir: PathBuf,
    armed: bool,
}

impl<'a> ServiceRestoreGuard<'a> {
    /// Persists `.setup-paused-service` before stopping the running service so even a hard kill
    /// (`SIGKILL` / power loss) can be auto-recovered on the next `lp-agent` startup.
    ///
    /// Requires holding [`SetupProcessLock`] so pause-marker mutations are serialized.
    pub fn pause_confirmed(
        ctrl: &'a dyn SetupServiceController,
        state_dir: &Path,
        _lock: &SetupProcessLock,
    ) -> Result<Self> {
        write_paused_marker(state_dir)?;
        match ctrl.stop_if_running() {
            Ok(true) => {
                agent_info!("setup", "已暂停运行中的后台服务以搜索设备");
                Ok(Self {
                    ctrl,
                    state_dir: state_dir.to_path_buf(),
                    armed: true,
                })
            }
            Ok(false) => {
                let _ = clear_paused_marker(state_dir);
                Ok(Self {
                    ctrl,
                    state_dir: state_dir.to_path_buf(),
                    armed: false,
                })
            }
            Err(err) => {
                // Only clear the recovery marker if the service is POSITIVELY confirmed still
                // `Running`. If `StopPending`, `Stopped`, or status query fails, keep the marker
                // on disk so the next startup recovers the service.
                if matches!(ctrl.service_state(), Ok(ServiceRunState::Running)) {
                    let _ = clear_paused_marker(state_dir);
                }
                Err(err)
            }
        }
    }

    /// Adopts a stale `.setup-paused-service` marker left behind by a previously crashed setup
    /// while the service is currently `Stopped`, rewriting the marker with this live process's
    /// identity so the service is guaranteed to be restarted and the marker cleared when this
    /// setup finishes or aborts (including under `--no-service`).
    pub fn adopt_stale_pause(
        ctrl: &'a dyn SetupServiceController,
        state_dir: &Path,
        _lock: &SetupProcessLock,
    ) -> Result<Self> {
        write_paused_marker(state_dir)?;
        agent_info!(
            "setup",
            "检测到上次异常中断遗留的服务暂停标记，接管并在本次结束后恢复后台服务"
        );
        Ok(Self {
            ctrl,
            state_dir: state_dir.to_path_buf(),
            armed: true,
        })
    }

    /// Creates an unarmed guard (used with `--no-service` or when the service was not running).
    pub fn inactive(ctrl: &'a dyn SetupServiceController, state_dir: &Path) -> Self {
        Self {
            ctrl,
            state_dir: state_dir.to_path_buf(),
            armed: false,
        }
    }

    /// Returns `true` when a previously active background service was paused.
    pub fn was_running(&self) -> bool {
        self.armed
    }

    /// Explicitly restores the paused background service and clears `.setup-paused-service` only
    /// after restart succeeds. Returns an error if restarting fails so the caller can report it.
    pub fn restore_now(&mut self) -> Result<()> {
        if !self.armed {
            return Ok(());
        }
        self.armed = false;
        if let Err(err) = self.ctrl.start_existing() {
            agent_error!("setup", "退出前恢复后台服务失败 reason={err}");
            bail!("恢复后台服务失败，请手启");
        }
        let _ = clear_paused_marker(&self.state_dir);
        agent_info!("setup", "引导提前结束，已恢复原后台服务运行");
        Ok(())
    }

    /// Disarms restoration and removes `.setup-paused-service` once `install_and_start` has
    /// successfully brought the service back online.
    pub fn disarm_after_start(&mut self) {
        self.armed = false;
        let _ = clear_paused_marker(&self.state_dir);
    }
}

impl Drop for ServiceRestoreGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Err(err) = self.ctrl.start_existing() {
            agent_warn!("setup", "退出前恢复后台服务失败 reason={err}");
        } else {
            let _ = clear_paused_marker(&self.state_dir);
            agent_info!("setup", "引导提前结束，已恢复原后台服务运行");
        }
    }
}

/// Handles any stale `.setup-paused-service` marker left by a previously crashed `setup` run,
/// INCLUDING when `--no-service` is set:
/// - If the service is already `Running`, clears the stale marker(s) and returns `Ok(None)`.
/// - If `StopPending`, fails closed and preserves the marker.
/// - If `Stopped` and `stop_service` is `true`, adopts the pause into a live [`ServiceRestoreGuard`]
///   so the service will be restarted and the marker removed when this run exits.
/// - If `Stopped` and `stop_service` is `false`, restarts the service immediately and clears the
///   marker (failing explicitly if recovery fails, never silently leaving a stopped service).
pub(crate) fn handle_stale_pause_before_setup<'a>(
    service_dir: &Path,
    opts_state_dir: &Path,
    stop_service: bool,
    svc: &'a dyn SetupServiceController,
    setup_lock: &SetupProcessLock,
) -> Result<Option<ServiceRestoreGuard<'a>>> {
    let stale_in_service = is_paused_marker_stale(service_dir);
    let stale_in_opts = service_dir != opts_state_dir && is_paused_marker_stale(opts_state_dir);
    if !stale_in_service && !stale_in_opts {
        return Ok(None);
    }
    let marker_dir = if stale_in_service {
        service_dir
    } else {
        opts_state_dir
    };
    let secondary_dir = (stale_in_service && stale_in_opts).then_some(opts_state_dir);

    match svc.service_state()? {
        ServiceRunState::Running => {
            let _ = clear_paused_marker(marker_dir);
            if let Some(sec) = secondary_dir {
                let _ = clear_paused_marker(sec);
            }
            agent_info!("setup", "后台服务已在运行，已清理上次异常遗留的暂停标记");
            Ok(None)
        }
        ServiceRunState::StopPending => bail!("后台服务正在停止，稍后重试"),
        ServiceRunState::Stopped => {
            if stop_service {
                let guard = ServiceRestoreGuard::adopt_stale_pause(svc, marker_dir, setup_lock)?;
                if let Some(sec) = secondary_dir {
                    let _ = clear_paused_marker(sec);
                }
                Ok(Some(guard))
            } else {
                if let Err(err) = recover_stale_paused_service_locked(marker_dir, svc, setup_lock) {
                    agent_error!("setup", "自动恢复上次中断遗留的后台服务失败 reason={err}");
                    bail!("无法恢复暂停服务，请用管理员运行");
                }
                if let Some(sec) = secondary_dir {
                    let _ = clear_paused_marker(sec);
                }
                Ok(None)
            }
        }
    }
}

/// Coordinates pausing a running background service after positive active-print drain confirmation.
///
/// Returns `Ok(None)` when the operator interactively declines pausing (caller should keep existing
/// config and exit cleanly without stopping the service).
pub(crate) async fn pause_running_service_if_needed<'a>(
    opts_state_dir: &Path,
    fallback_service_dir: &Path,
    stop_service: bool,
    io: &mut dyn SetupIo,
    svc: &'a dyn SetupServiceController,
    setup_lock: &SetupProcessLock,
) -> Result<Option<ServiceRestoreGuard<'a>>> {
    match svc.service_state()? {
        ServiceRunState::Stopped => Ok(Some(ServiceRestoreGuard::inactive(
            svc,
            fallback_service_dir,
        ))),
        ServiceRunState::StopPending => bail!("后台服务正在停止，稍后重试"),
        ServiceRunState::Running => {
            if !stop_service {
                if !io.is_tty() {
                    bail!("运行中，加 --stop-service");
                }
                if !confirm_pause_running_service(io)? {
                    io.write_line("已保留原配置，未停止服务");
                    return Ok(None);
                }
            }
            let running_dir = svc
                .resolve_running_service_state_dir(opts_state_dir)
                .map_err(|err| {
                    agent_error!("setup", "无法确认运行中后台服务的状态目录 reason={err}");
                    anyhow::anyhow!("无法确认服务目录，未停止服务")
                })?;
            let drain_guard = SetupDrainGuard::enter(&running_dir, setup_lock).map_err(|err| {
                agent_error!(
                    "setup",
                    "写入服务排空标记失败 dir={} reason={err}",
                    running_dir.display()
                );
                anyhow::anyhow!("无权访问服务目录，未停止服务")
            })?;
            wait_for_active_prints_to_drain(&running_dir, &drain_guard, io).await?;
            let guard = ServiceRestoreGuard::pause_confirmed(svc, &running_dir, setup_lock)?;
            drop(drain_guard);
            Ok(Some(guard))
        }
    }
}

fn confirm_pause_running_service(io: &mut dyn SetupIo) -> Result<bool> {
    io.write_prompt("后台服务运行中，暂停调整？[y/N] ");
    let Some(answer) = io.read_line()? else {
        bail!("已取消配置");
    };
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// Waits for positive confirmation (`ActivePrintStatus::Live(0)`) from the running daemon before
/// allowing the service to be stopped. Any missing, unreadable, corrupt, or stale status file
/// fails closed immediately with a concise message without stopping the service.
async fn wait_for_active_prints_to_drain(
    service_dir: &Path,
    drain_guard: &SetupDrainGuard,
    io: &mut dyn SetupIo,
) -> Result<()> {
    let mut notified = false;
    let mut last_refresh = tokio::time::Instant::now();
    loop {
        if io.is_cancelled() {
            bail!("已取消配置");
        }
        match runtime_status::read_active_print_status(service_dir) {
            ActivePrintStatus::Live(0) => break,
            ActivePrintStatus::Live(_) => {
                if !notified {
                    io.write_line("正在打印，请稍候");
                    agent_info!("setup", "检测到后台服务正在打印，等待完成后再暂停");
                    notified = true;
                }
                if last_refresh.elapsed() >= std::time::Duration::from_secs(5) {
                    let _ = drain_guard.refresh();
                    last_refresh = tokio::time::Instant::now();
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            ActivePrintStatus::Missing => {
                agent_error!(
                    "setup",
                    "运行中后台服务缺少打印状态文件，拒绝停止服务 dir={}",
                    service_dir.display()
                );
                bail!("无法确认打印状态，未停止服务");
            }
            ActivePrintStatus::Unreadable => {
                agent_error!(
                    "setup",
                    "无权读取后台服务打印状态文件，拒绝停止服务 dir={}",
                    service_dir.display()
                );
                bail!("无权读取打印状态，未停止服务");
            }
            ActivePrintStatus::Corrupt => {
                agent_error!(
                    "setup",
                    "后台服务打印状态文件损坏，拒绝停止服务 dir={}",
                    service_dir.display()
                );
                bail!("打印状态文件损坏，未停止服务");
            }
            ActivePrintStatus::StaleOwner => {
                agent_error!(
                    "setup",
                    "后台服务打印状态文件归属进程已失效，拒绝停止服务 dir={}",
                    service_dir.display()
                );
                bail!("服务状态已失效，未停止服务");
            }
        }
    }
    if io.is_cancelled() {
        bail!("已取消配置");
    }
    Ok(())
}
