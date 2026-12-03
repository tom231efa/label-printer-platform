//! Windows Service Control Manager (SCM) installation, removal, runtime dispatcher, privilege
//! verification, and safe self-deletion via same-volume rename + `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)`.

#[path = "windows_scm_helpers.rs"]
mod helpers;
use helpers::recover_windows_wifi_state;
pub use helpers::{query_service_state_dir, query_service_state_dir_checked};

use crate::{
    agent_error, agent_info, agent_warn,
    ble::default_ble_backend,
    bt::default_bt_classic_backend,
    catalog::CatalogStore,
    client::{ClientConfig, ClientStopReason, PlatformClient},
    logging::{self, FileSinkGuard},
    service::{
        SERVICE_NAME, ServiceRunState, private_acl, scm_state, uninstall_from_running_agent,
        windows::{WindowsInstallPlan, WindowsUninstallPlan},
    },
    session::{ConcurrencyOverrides, DeviceManager, SessionConfig},
    state::StateStore,
    usb::default_usb_backend,
};
use anyhow::{Context, Result, bail};
use lp_agent_proto::EpsonEp0Recipient;
use std::{
    fs,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::Duration,
};
use tokio::sync::watch;
use windows_sys::Win32::{
    Foundation::{
        ERROR_FAILED_SERVICE_CONTROLLER_CONNECT, ERROR_SERVICE_ALREADY_RUNNING,
        ERROR_SERVICE_CANNOT_ACCEPT_CTRL, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_EXISTS,
        ERROR_SERVICE_NOT_ACTIVE, GetLastError, NO_ERROR,
    },
    Security::{
        AllocateAndInitializeSid, CheckTokenMembership, FreeSid, PSID, SECURITY_NT_AUTHORITY,
    },
    Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
    System::{
        Services::{
            ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
            CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
            RegisterServiceCtrlHandlerExW, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE,
            SC_MANAGER_ALL_ACCESS, SC_MANAGER_CONNECT, SERVICE_ACCEPT_SHUTDOWN,
            SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS, SERVICE_AUTO_START,
            SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_FAILURE_ACTIONS,
            SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
            SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW,
            SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
            SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE, SERVICE_STOP,
            SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
            SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW,
        },
        SystemServices::{DOMAIN_ALIAS_RID_ADMINS, SECURITY_BUILTIN_DOMAIN_RID},
    },
};

struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
}

/// Checks whether the current process token is a member of `BUILTIN\Administrators`.
pub fn is_windows_admin() -> bool {
    let mut sid: PSID = null_mut();
    let ok = unsafe {
        AllocateAndInitializeSid(
            &SECURITY_NT_AUTHORITY,
            2,
            SECURITY_BUILTIN_DOMAIN_RID as u32,
            DOMAIN_ALIAS_RID_ADMINS as u32,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        )
    };
    if ok == 0 || sid.is_null() {
        return false;
    }
    let mut is_member: i32 = 0;
    let checked = unsafe { CheckTokenMembership(null_mut(), sid, &mut is_member) };
    unsafe {
        FreeSid(sid);
    }
    checked != 0 && is_member != 0
}

/// Checks whether a Windows Service with the given name is already registered.
pub fn service_exists(name: &str) -> bool {
    let scm = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_ALL_ACCESS) };
    if scm.is_null() {
        return false;
    }
    let _scm_guard = ScHandle(scm);
    let wide = to_wide_nul(name);
    let svc = unsafe { OpenServiceW(scm, wide.as_ptr(), SERVICE_ALL_ACCESS) };
    if svc.is_null() {
        false
    } else {
        let _svc_guard = ScHandle(svc);
        true
    }
}

/// Queries the Windows Service tri-state status using minimal read-only SCM/service access
/// (`SC_MANAGER_CONNECT` + `SERVICE_QUERY_STATUS`) so unprivileged callers (`--no-service`) can
/// still detect an active background service. Never treats a query failure as `Stopped`.
pub fn query_service_state(name: &str) -> Result<ServiceRunState> {
    let scm = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        bail!("打开 Windows 服务管理器失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    let scm_guard = ScHandle(scm);
    let name_w = to_wide_nul(name);
    let svc = unsafe { OpenServiceW(scm_guard.0, name_w.as_ptr(), SERVICE_QUERY_STATUS) };
    if svc.is_null() {
        let err = unsafe { GetLastError() };
        if err == ERROR_SERVICE_DOES_NOT_EXIST {
            return Ok(ServiceRunState::Stopped);
        }
        bail!("打开服务失败（错误码 {err}）");
    }
    let guard = ScHandle(svc);
    query_handle_state(guard.0)
}

fn query_handle_state(svc: SC_HANDLE) -> Result<ServiceRunState> {
    let mut status: SERVICE_STATUS = SERVICE_STATUS::default();
    if unsafe { QueryServiceStatus(svc, &mut status) } == 0 {
        bail!("查询服务状态失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(scm_state::classify_windows_service_state(
        status.dwCurrentState,
    ))
}

/// Stops a running or stop-pending Windows Service by name and waits until `SERVICE_STOPPED`.
///
/// - Query failures ALWAYS return `Err` (never `Ok(false)`).
/// - `SERVICE_STOP_PENDING` waits until `SERVICE_STOPPED` or timeout.
/// - Returns `Ok(true)` if the service was active/stopping and confirmed stopped, or `Ok(false)`
///   only when absent or already `SERVICE_STOPPED`.
pub fn stop_service_by_name(name: &str) -> Result<bool> {
    let scm = open_scm()?;
    stop_service_with_status(scm.0, name)
}

/// Starts an already-registered Windows Service by name.
pub fn start_service_by_name(name: &str) -> Result<()> {
    let scm = open_scm()?;
    let name_w = to_wide_nul(name);
    let svc = unsafe { OpenServiceW(scm.0, name_w.as_ptr(), SERVICE_ALL_ACCESS) };
    if svc.is_null() {
        bail!("打开服务失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    let guard = ScHandle(svc);
    start_service(guard.0)
}

/// Installs or updates the Windows Service, binary, and restricted state directory ACL.
pub fn execute_install(plan: &WindowsInstallPlan) -> Result<()> {
    let scm = open_scm()?;

    if plan.stop_existing_service {
        stop_service_if_running(scm.0, &plan.service.name)?;
    }

    if let Some((src, dst)) = &plan.copy_binary {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建安装目录失败: {}", parent.display()))?;
        }
        let tmp = dst.with_extension(format!("new-{}.exe", uuid::Uuid::new_v4()));
        fs::copy(src, &tmp).with_context(|| format!("复制程序文件失败: {}", dst.display()))?;
        if dst.exists() {
            let _ = fs::remove_file(dst);
        }
        fs::rename(&tmp, dst).with_context(|| {
            let _ = fs::remove_file(&tmp);
            format!("替换程序文件失败: {}", dst.display())
        })?;
    }

    private_acl::harden_state_dir_and_known_files(&plan.state_dir)?;

    let svc = create_or_update_service(scm.0, plan)?;
    configure_service_metadata(svc.0, plan)?;
    start_service(svc.0)?;
    Ok(())
}

/// Stops/deletes the Windows Service, recovers Wi-Fi Direct NICs, clears credentials/state one by
/// one, and removes the program files using official same-volume rename +
/// `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)` if running.
pub fn execute_uninstall(plan: &WindowsUninstallPlan) -> Result<()> {
    execute_uninstall_inner(plan, true, false)
}

/// Completes privileged Windows service removal after `uninstall_from_running_agent` has already
/// run Wi-Fi Direct NIC recovery and single-file local state cleanup.
pub fn execute_uninstall_after_local_cleanup(
    plan: &WindowsUninstallPlan,
    preserve_wifi_restore: bool,
) -> Result<()> {
    execute_uninstall_inner(plan, false, preserve_wifi_restore)
}

fn execute_uninstall_inner(
    plan: &WindowsUninstallPlan,
    run_wifi_recovery: bool,
    initial_preserve_wifi_restore: bool,
) -> Result<()> {
    if let Ok(scm) = open_scm() {
        if plan.stop_service {
            let _ = stop_service_if_running(scm.0, &plan.service_name);
        }
        if plan.delete_service {
            let _ = delete_service_if_present(scm.0, &plan.service_name);
        }
    }

    let preserve_wifi_restore = if run_wifi_recovery {
        crate::service::recover_wifi_and_clear_local_state(&plan.state_dir).is_err()
    } else {
        crate::service::clear_local_state_files_with_options(
            &plan.state_dir,
            initial_preserve_wifi_restore,
        );
        initial_preserve_wifi_restore
    };

    if plan.state_dir.exists()
        && !preserve_wifi_restore
        && let Err(err) = fs::remove_dir(&plan.state_dir)
    {
        agent_warn!(
            "uninstall",
            "状态目录未能删除 state_dir={} reason={err}",
            plan.state_dir.display()
        );
    }

    remove_binary_and_install_dir(
        &plan.binary_path,
        &plan.install_dir,
        &plan.deferred_delete_temp_dir,
    )
}

fn open_scm() -> Result<ScHandle> {
    let scm = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_ALL_ACCESS) };
    if scm.is_null() {
        bail!("打开服务管理器失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(ScHandle(scm))
}

fn create_or_update_service(scm: SC_HANDLE, plan: &WindowsInstallPlan) -> Result<ScHandle> {
    let name_w = to_wide_nul(&plan.service.name);
    let display_w = to_wide_nul(&plan.service.display_name);
    let bin_w = to_wide_nul(&plan.service.binary_command_line);

    let created = unsafe {
        CreateServiceW(
            scm,
            name_w.as_ptr(),
            display_w.as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            bin_w.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(), // LocalSystem
            null(),
        )
    };
    if !created.is_null() {
        return Ok(ScHandle(created));
    }

    let err = unsafe { GetLastError() };
    if err != ERROR_SERVICE_EXISTS {
        bail!("注册系统服务失败（错误码 {err}）");
    }

    let existing = unsafe { OpenServiceW(scm, name_w.as_ptr(), SERVICE_ALL_ACCESS) };
    if existing.is_null() {
        bail!("打开已有服务失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    let guard = ScHandle(existing);
    let updated = unsafe {
        ChangeServiceConfigW(
            guard.0,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            bin_w.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
            display_w.as_ptr(),
        )
    };
    if updated == 0 {
        bail!("更新服务配置失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(guard)
}

fn configure_service_metadata(svc: SC_HANDLE, plan: &WindowsInstallPlan) -> Result<()> {
    let mut desc_w = to_wide_nul(&plan.service.description);
    let desc = SERVICE_DESCRIPTIONW {
        lpDescription: desc_w.as_mut_ptr(),
    };
    unsafe {
        ChangeServiceConfig2W(svc, SERVICE_CONFIG_DESCRIPTION, (&raw const desc).cast());
    }

    let mut actions = [
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: plan.service.restart_delay_ms,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: plan.service.restart_delay_ms,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: plan.service.restart_delay_ms,
        },
    ];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: plan.service.failure_reset_secs,
        lpRebootMsg: null_mut(),
        lpCommand: null_mut(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    unsafe {
        ChangeServiceConfig2W(
            svc,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            (&raw const failure).cast(),
        );
    }
    Ok(())
}

fn start_service(svc: SC_HANDLE) -> Result<()> {
    let ok = unsafe { StartServiceW(svc, 0, null()) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err != ERROR_SERVICE_ALREADY_RUNNING {
            bail!("启动系统服务失败（错误码 {err}）");
        }
    }
    Ok(())
}

fn stop_service_if_running(scm: SC_HANDLE, name: &str) -> Result<()> {
    let _ = stop_service_with_status(scm, name)?;
    Ok(())
}

fn stop_service_with_status(scm: SC_HANDLE, name: &str) -> Result<bool> {
    let name_w = to_wide_nul(name);
    let svc = unsafe { OpenServiceW(scm, name_w.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_STOP) };
    if svc.is_null() {
        let err = unsafe { GetLastError() };
        if err == ERROR_SERVICE_DOES_NOT_EXIST {
            return Ok(false);
        }
        bail!("打开服务失败（错误码 {err}）");
    }
    let guard = ScHandle(svc);
    const STOP_TIMEOUT_SECS: u64 = 30;
    scm_state::stop_service_with_deadline(
        Duration::from_secs(STOP_TIMEOUT_SECS),
        Duration::from_millis(200),
        || query_handle_state(guard.0),
        || {
            let mut status: SERVICE_STATUS = SERVICE_STATUS::default();
            let ok = unsafe { ControlService(guard.0, SERVICE_CONTROL_STOP, &mut status) };
            if ok != 0 {
                return Ok(());
            }
            let err = unsafe { GetLastError() };
            if err == ERROR_SERVICE_NOT_ACTIVE {
                return Ok(());
            }
            if err == ERROR_SERVICE_CANNOT_ACCEPT_CTRL
                && query_handle_state(guard.0)? == ServiceRunState::StopPending
            {
                return Ok(());
            }
            bail!("发送停止服务指令失败（错误码 {err}）")
        },
        thread::sleep,
    )
}

fn delete_service_if_present(scm: SC_HANDLE, name: &str) -> Result<()> {
    let name_w = to_wide_nul(name);
    let svc = unsafe { OpenServiceW(scm, name_w.as_ptr(), SERVICE_ALL_ACCESS) };
    if svc.is_null() {
        return Ok(());
    }
    let guard = ScHandle(svc);
    let ok = unsafe { DeleteService(guard.0) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err != ERROR_SERVICE_DOES_NOT_EXIST {
            bail!("注销系统服务失败（错误码 {err}）");
        }
    }
    Ok(())
}

/// Removes `binary_path` and `install_dir`. When Windows locks the currently executing `.exe`,
/// renames it to a unique file inside `temp_dir` (freeing `install_dir` for immediate removal and
/// keeping re-install safe) and schedules deletion on next boot via `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)`.
fn remove_binary_and_install_dir(
    binary_path: &Path,
    install_dir: &Path,
    temp_dir: &Path,
) -> Result<()> {
    if binary_path.exists() && fs::remove_file(binary_path).is_err() {
        let _ = fs::create_dir_all(temp_dir);
        let moved = temp_dir.join(format!("lp-agent-removed-{}.exe", uuid::Uuid::new_v4()));
        if fs::rename(binary_path, &moved).is_ok() {
            schedule_delete_on_reboot(&moved)?;
        } else {
            // Cross-volume fallback: queue file first, then empty directory (Microsoft Learn order).
            schedule_delete_on_reboot(binary_path)?;
            if install_dir.exists() {
                schedule_delete_on_reboot(install_dir)?;
            }
            return Ok(());
        }
    }
    if install_dir.exists() && fs::remove_dir(install_dir).is_err() {
        let _ = schedule_delete_on_reboot(install_dir);
    }
    Ok(())
}

fn schedule_delete_on_reboot(path: &Path) -> Result<()> {
    let wide = to_wide_nul(&path.display().to_string());
    let ok = unsafe { MoveFileExW(wide.as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
    if ok == 0 {
        bail!("登记重启清理失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(())
}

struct ServiceLaunchContext {
    handle: tokio::runtime::Handle,
    state_dir: PathBuf,
    ep0_recipient: EpsonEp0Recipient,
    concurrency: ConcurrencyOverrides,
}

static SERVICE_CTX: OnceLock<Mutex<Option<ServiceLaunchContext>>> = OnceLock::new();
static SERVICE_SHUTDOWN: OnceLock<Mutex<Option<watch::Sender<bool>>>> = OnceLock::new();
static SERVICE_STATUS_HANDLE_CELL: OnceLock<Mutex<usize>> = OnceLock::new();

/// Enters the Windows SCM service dispatcher loop using the active Tokio runtime handle.
pub async fn run_as_service(
    state_dir: PathBuf,
    ep0_recipient: EpsonEp0Recipient,
    concurrency: ConcurrencyOverrides,
) -> Result<String> {
    let handle = tokio::runtime::Handle::current();
    *SERVICE_CTX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("service ctx lock") = Some(ServiceLaunchContext {
        handle,
        state_dir,
        ep0_recipient,
        concurrency,
    });

    tokio::task::spawn_blocking(move || {
        let mut name_w = to_wide_nul(SERVICE_NAME);
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: name_w.as_mut_ptr(),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW::default(),
        ];
        let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_FAILED_SERVICE_CONTROLLER_CONNECT {
                bail!("此参数仅供 Windows 服务管理器启动");
            }
            bail!("启动服务分发器失败（错误码 {err}）");
        }
        Ok("服务已停止".to_owned())
    })
    .await
    .context("服务线程异常退出")?
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut windows_sys::core::PWSTR) {
    let name_w = to_wide_nul(SERVICE_NAME);
    let status_handle = unsafe {
        RegisterServiceCtrlHandlerExW(name_w.as_ptr(), Some(service_ctrl_handler), null())
    };
    if status_handle.is_null() {
        return;
    }
    *SERVICE_STATUS_HANDLE_CELL
        .get_or_init(|| Mutex::new(0))
        .lock()
        .expect("status handle lock") = status_handle as usize;

    report_status(status_handle, SERVICE_START_PENDING, 0, NO_ERROR);

    let Some(ctx) = SERVICE_CTX
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|mut g| g.take())
    else {
        report_status(status_handle, SERVICE_STOPPED, 0, 1);
        return;
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    *SERVICE_SHUTDOWN
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("shutdown lock") = Some(shutdown_tx);

    let exit_code = ctx.handle.block_on(async move {
        crate::crash::install_crash_handlers();
        let _log_guard =
            FileSinkGuard::new(logging::init_global_file_logger(&ctx.state_dir, false));
        agent_info!(
            "service",
            "代理启动 version={} os={} arch={} mode=service state_dir={}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            ctx.state_dir.display()
        );
        let store = StateStore::new(&ctx.state_dir);
        let creds = match store.load_credentials() {
            Ok(Some(creds)) => creds,
            Ok(None) => {
                agent_error!("state", "服务启动失败：未找到凭据文件");
                return 1u32;
            }
            Err(_) => {
                return 1u32;
            }
        };
        let journal = match store.open_journal() {
            Ok(journal) => Arc::new(journal),
            Err(err) => {
                agent_error!("state", "打开写入日志失败 reason={err}");
                return 1u32;
            }
        };
        if let Err(err) = journal.finalize_interrupted_on_startup() {
            agent_error!("job", "恢复中断作业记录失败 reason={err}");
        }
        crate::wifi::windows::set_default_state_dir(ctx.state_dir.clone());
        recover_windows_wifi_state(&ctx.state_dir, "启动恢复").await;
        let effective_concurrency =
            match ConcurrencyOverrides::load_effective(&ctx.state_dir, ctx.concurrency) {
                Ok(overrides) => overrides,
                Err(err) => {
                    agent_error!("state", "读取代理并发配置失败 reason={err}");
                    return 1u32;
                }
            };
        let session_cfg = SessionConfig {
            default_ep0_recipient: ctx.ep0_recipient,
            concurrency_overrides: effective_concurrency,
            ..SessionConfig::default()
        };
        let mgr = DeviceManager::new(
            default_usb_backend(),
            CatalogStore::embedded(),
            journal,
            session_cfg,
        )
        .with_bluetooth(default_bt_classic_backend())
        .with_ble(default_ble_backend())
        .with_default_wifi(&ctx.state_dir)
        .with_selection_state_dir(&ctx.state_dir)
        .with_runtime_status_dir(&ctx.state_dir);
        let client = match PlatformClient::new(ClientConfig::from_credentials(creds), mgr) {
            Ok(client) => client,
            Err(err) => {
                agent_error!("client", "初始化平台客户端失败 reason={err}");
                return 1u32;
            }
        };

        report_status(
            status_handle,
            SERVICE_RUNNING,
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
            NO_ERROR,
        );
        if crate::runtime_status::clear_stale_paused_marker_on_service_start(&ctx.state_dir) {
            agent_info!(
                "service",
                "Windows 系统服务启动，已清理上次异常遗留的暂停标记"
            );
        }
        agent_info!("service", "Windows 系统服务已进入运行状态");

        let run_outcome = client.run_with_outcome(shutdown_rx).await;
        // Always disconnect any isolated secondary Wi-Fi Direct NIC and restore original route/DNS
        // settings before uninstall removes `state_dir` or SCM marks the service stopped.
        let post_cleanup = recover_windows_wifi_state(&ctx.state_dir, "停机清理").await;

        match run_outcome {
            Ok(outcome) => match outcome.reason {
                ClientStopReason::Shutdown => {
                    if outcome.wifi_cleanup.is_cleaned() && post_cleanup.is_cleaned() {
                        agent_info!(
                            "service",
                            "Windows 系统服务已停止 reason=shutdown wifi_cleanup=cleaned"
                        );
                    } else {
                        let status = if !outcome.wifi_cleanup.is_cleaned() {
                            &outcome.wifi_cleanup
                        } else {
                            &post_cleanup
                        };
                        agent_warn!(
                            "service",
                            "Windows 系统服务已停止但无线直连清理未完成 wifi_cleanup={} reason={}",
                            status.status_tag(),
                            status.reason().unwrap_or("")
                        );
                    }
                    NO_ERROR
                }
                ClientStopReason::UninstallRequested(_) => {
                    let _ = uninstall_from_running_agent(&ctx.state_dir, true);
                    NO_ERROR
                }
                ClientStopReason::Unauthorized(msg) => {
                    agent_error!("service", "服务停止（认证失败） reason={msg}");
                    NO_ERROR
                }
                ClientStopReason::ProtocolUnsupported(msg) => {
                    agent_error!("service", "服务停止（协议不兼容） reason={msg}");
                    NO_ERROR
                }
            },
            Err(err) => {
                agent_error!("service", "服务主循环异常退出 reason={err}");
                1u32
            }
        }
    });

    if let Some(m) = SERVICE_SHUTDOWN.get()
        && let Ok(mut g) = m.lock()
    {
        *g = None;
    }
    report_status(status_handle, SERVICE_STOPPED, 0, exit_code);
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    _event_type: u32,
    _event_data: *mut core::ffi::c_void,
    _context: *mut core::ffi::c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            agent_info!("service", "收到 Windows 服务停止控制信号 control={control}");
            if let Some(m) = SERVICE_STATUS_HANDLE_CELL.get()
                && let Ok(g) = m.lock()
                && *g != 0
            {
                report_status(
                    *g as SERVICE_STATUS_HANDLE,
                    SERVICE_STOP_PENDING,
                    0,
                    NO_ERROR,
                );
            }
            if let Some(m) = SERVICE_SHUTDOWN.get()
                && let Ok(g) = m.lock()
                && let Some(tx) = g.as_ref()
            {
                let _ = tx.send(true);
            }
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => NO_ERROR,
    }
}

fn report_status(
    handle: SERVICE_STATUS_HANDLE,
    state: SERVICE_STATUS_CURRENT_STATE,
    accepted: u32,
    win32_exit: u32,
) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: accepted,
        dwWin32ExitCode: win32_exit,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: match state {
            SERVICE_START_PENDING => 5_000,
            SERVICE_STOP_PENDING => 30_000,
            _ => 0,
        },
    };
    unsafe {
        SetServiceStatus(handle, &status);
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
