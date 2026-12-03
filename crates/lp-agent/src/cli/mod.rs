//! Command-line subcommand execution for `lp-agent`.

#[cfg(feature = "mock-wifi-cli")]
mod mock_wifi_fixture;
mod parse;
pub mod setup;
pub mod setup_io;
pub mod setup_service;
pub(crate) mod wifi_diag;

pub use parse::{help_text, parse_args, parse_args_with_default_setup};
pub use wifi_diag::WifiDiagCommand;

use crate::{
    agent_error, agent_info, agent_warn,
    ble::{BleBackend, unsupported::UnsupportedBleBackend},
    bt::{BtClassicBackend, unsupported::UnsupportedBtClassicBackend},
    catalog::CatalogStore,
    client::{ClientConfig, ClientStopReason, PlatformClient, enroll_agent},
    logging::{self, FileSinkGuard, read_recent_logs},
    service::{
        InstallOptions, UninstallOptions, default_service_state_dir, install_service,
        run_windows_service, uninstall_from_running_agent, uninstall_service,
    },
    session::{ConcurrencyOverrides, DeviceManager, SessionConfig},
    state::{StateStore, WriteJournal, default_state_dir},
    usb::UsbBackend,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::{
    DeviceProbeRequest, EpsonEp0Recipient, SwitchEditorLiteRequest, TransportKind,
};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::watch;

/// Parsed top-level CLI commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    List {
        json: bool,
    },
    Probe {
        device_key: String,
        transport: Option<TransportKind>,
        timeout_ms: Option<u64>,
        ep0_recipient: EpsonEp0Recipient,
        json: bool,
    },
    SendFile {
        device_key: String,
        transport: Option<TransportKind>,
        file: PathBuf,
        allow_raw_send: bool,
        timeout_ms: u64,
    },
    SwitchEditorLite {
        device_key: String,
        timeout_ms: Option<u64>,
    },
    Enroll {
        server: String,
        code: String,
        state_dir: PathBuf,
        ca_cert: Option<PathBuf>,
        allow_insecure_lan: bool,
    },
    Run {
        state_dir: PathBuf,
        ep0_recipient: EpsonEp0Recipient,
        service: bool,
        concurrency: ConcurrencyOverrides,
        #[cfg(feature = "mock-wifi-cli")]
        mock_wifi_fixture: Option<PathBuf>,
    },
    Setup {
        server: Option<String>,
        code: Option<String>,
        state_dir: PathBuf,
        ca_cert: Option<PathBuf>,
        allow_insecure_lan: bool,
        select_all: bool,
        select: Vec<String>,
        deselect: Vec<String>,
        replace_selection: bool,
        add_wifi_ssid: Option<String>,
        add_wifi_model: Option<String>,
        stop_service: bool,
        no_service: bool,
        #[cfg(feature = "mock-wifi-cli")]
        mock_wifi_fixture: Option<PathBuf>,
    },
    Install {
        server: String,
        code: Option<String>,
        state_dir: PathBuf,
        ca_cert: Option<PathBuf>,
        allow_insecure_lan: bool,
    },
    Uninstall {
        state_dir: PathBuf,
        from_service: bool,
    },
    Logs {
        state_dir: Option<PathBuf>,
        lines: usize,
    },
    WifiDiag(WifiDiagCommand),
    Licenses,
}

/// Executes a parsed CLI command using only a USB backend (kept for USB-only test callers).
pub async fn execute_command(
    cmd: Command,
    backend: Arc<dyn UsbBackend>,
    shutdown: watch::Receiver<bool>,
) -> Result<String> {
    execute_command_with_bt(
        cmd,
        backend,
        Arc::new(UnsupportedBtClassicBackend),
        shutdown,
    )
    .await
}

/// Executes a parsed CLI command using the supplied USB and Bluetooth Classic backends.
pub async fn execute_command_with_bt(
    cmd: Command,
    backend: Arc<dyn UsbBackend>,
    bt_backend: Arc<dyn BtClassicBackend>,
    shutdown: watch::Receiver<bool>,
) -> Result<String> {
    execute_command_with_transports(
        cmd,
        backend,
        bt_backend,
        Arc::new(UnsupportedBleBackend),
        shutdown,
    )
    .await
}

/// Executes a parsed CLI command using the supplied USB, Bluetooth Classic, and BLE backends.
pub async fn execute_command_with_transports(
    cmd: Command,
    backend: Arc<dyn UsbBackend>,
    bt_backend: Arc<dyn BtClassicBackend>,
    ble_backend: Arc<dyn BleBackend>,
    shutdown: watch::Receiver<bool>,
) -> Result<String> {
    match cmd {
        Command::Help => Ok(help_text().to_owned()),
        Command::Version => Ok(format!("lp-agent {}", env!("CARGO_PKG_VERSION"))),
        Command::List { json } => {
            let mgr = DeviceManager::new(
                backend,
                CatalogStore::embedded(),
                Arc::new(WriteJournal::in_memory()),
                SessionConfig::default(),
            )
            .with_bluetooth(bt_backend)
            .with_ble(ble_backend);
            let reported = mgr.list_all_discovered_devices().await?;
            if json {
                return Ok(serde_json::to_string_pretty(&reported)?);
            }
            if reported.is_empty() {
                return Ok("未检测到已支持设备".into());
            }
            let mut lines = Vec::with_capacity(reported.len());
            for dev in reported {
                let mfg = dev.manufacturer.as_deref().unwrap_or("未知");
                let model = dev.model.as_deref().unwrap_or("待探测");
                let id_col = match (dev.vid, dev.pid) {
                    (Some(vid), Some(pid)) => format!("{vid:04x}:{pid:04x}"),
                    _ => dev.port_path.clone().unwrap_or_else(|| "-".into()),
                };
                let mode = if dev.editor_lite {
                    "精简模式"
                } else if !dev.online {
                    "离线/未唤醒"
                } else {
                    "打印模式"
                };
                let mut line = format!(
                    "{}\t{}\t{} {}\t{}\t{}",
                    dev.transport, dev.device_key, mfg, model, id_col, mode
                );
                if let Some(warn) = &dev.location_warning {
                    line.push_str(&format!("\t{warn}"));
                }
                lines.push(line);
            }
            Ok(lines.join("\n"))
        }
        Command::Probe {
            device_key,
            transport,
            timeout_ms,
            ep0_recipient,
            json,
        } => {
            let cfg = SessionConfig {
                default_ep0_recipient: ep0_recipient,
                ..SessionConfig::default()
            };
            let mgr = DeviceManager::new(
                backend,
                CatalogStore::embedded(),
                Arc::new(WriteJournal::in_memory()),
                cfg,
            )
            .with_bluetooth(bt_backend)
            .with_ble(ble_backend);
            let resolved_transport = resolve_cli_transport(&mgr, transport, &device_key).await;
            let res = mgr
                .probe(&DeviceProbeRequest {
                    device_key,
                    transport: resolved_transport,
                    adapter: None,
                    model: None,
                    timeout_ms,
                    no_connect: false,
                })
                .await;
            if json {
                return Ok(serde_json::to_string_pretty(&res)?);
            }
            if !res.ok {
                let msg = res.error_message.as_deref().unwrap_or("设备探测失败");
                bail!("{msg}");
            }
            let b64 = res.raw_status_b64.as_deref().unwrap_or("");
            let raw = BASE64.decode(b64).unwrap_or_default();
            let hex: String = raw.iter().map(|b| format!("{b:02X}")).collect();
            let model = res.model_hint.as_deref().unwrap_or("未知");
            Ok(format!(
                "型号：{model}\n长度：{} 字节\n原始状态：{hex}",
                raw.len()
            ))
        }
        Command::SendFile {
            device_key,
            transport,
            file,
            allow_raw_send,
            timeout_ms,
        } => {
            ensure!(allow_raw_send, "原始发送默认关闭，请加开关");
            let data = fs::read(&file).context("读取文件失败")?;
            let mgr = DeviceManager::new(
                backend,
                CatalogStore::embedded(),
                Arc::new(WriteJournal::in_memory()),
                SessionConfig::default(),
            )
            .with_bluetooth(bt_backend)
            .with_ble(ble_backend);
            let resolved_transport = resolve_cli_transport(&mgr, transport, &device_key).await;
            let sent = mgr
                .send_raw_debug_for_transport(
                    resolved_transport,
                    &device_key,
                    &data,
                    Duration::from_millis(timeout_ms.max(500)),
                )
                .await?;
            Ok(format!("已发送 {sent} 字节"))
        }
        Command::SwitchEditorLite {
            device_key,
            timeout_ms,
        } => {
            let mgr = DeviceManager::new(
                backend,
                CatalogStore::embedded(),
                Arc::new(WriteJournal::in_memory()),
                SessionConfig::default(),
            );
            let res = mgr
                .switch_editor_lite(&SwitchEditorLiteRequest {
                    device_key,
                    timeout_ms,
                })
                .await;
            if !res.ok {
                bail!("{}", res.error_message.as_deref().unwrap_or("切换模式失败"));
            }
            match res.new_device_key {
                Some(key) => Ok(format!("已切换，新设备键：{key}")),
                None => Ok("已发送模式切换指令".into()),
            }
        }
        Command::Enroll {
            server,
            code,
            state_dir,
            ca_cert,
            allow_insecure_lan,
        } => {
            let _log_guard =
                FileSinkGuard::new(logging::init_global_file_logger(&state_dir, false));
            let store = StateStore::new(state_dir);
            let creds = enroll_agent(
                &server,
                &code,
                ca_cert.as_deref(),
                allow_insecure_lan,
                &store,
            )
            .await?;
            Ok(format!("登记完成：{}", creds.agent_id))
        }
        Command::Run {
            state_dir,
            ep0_recipient,
            service,
            concurrency,
            #[cfg(feature = "mock-wifi-cli")]
            mock_wifi_fixture,
        } => {
            if service {
                return run_windows_service(state_dir, ep0_recipient, concurrency).await;
            }
            let _log_guard = FileSinkGuard::new(logging::init_global_file_logger(&state_dir, true));
            agent_info!(
                "service",
                "代理启动 version={} os={} arch={} mode=foreground state_dir={}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                state_dir.display()
            );
            let effective_concurrency =
                ConcurrencyOverrides::load_effective(&state_dir, concurrency)?;
            let store = StateStore::new(&state_dir);
            let creds = match store.load_credentials()? {
                Some(creds) => creds,
                None => {
                    agent_error!("state", "未找到凭据文件，请先执行 enroll");
                    bail!("尚未登记，请先执行 enroll");
                }
            };
            let journal = Arc::new(store.open_journal()?);
            journal.finalize_interrupted_on_startup()?;
            let session_cfg = SessionConfig {
                default_ep0_recipient: ep0_recipient,
                concurrency_overrides: effective_concurrency,
                ..SessionConfig::default()
            };
            #[cfg(feature = "mock-wifi-cli")]
            let mgr = {
                let resolved_fixture = mock_wifi_fixture.or_else(|| {
                    std::env::var_os(mock_wifi_fixture::MOCK_WIFI_FIXTURE_ENV)
                        .filter(|v| !v.is_empty())
                        .map(PathBuf::from)
                });
                if let Some(fixture_path) = resolved_fixture {
                    let (mock_wifi, hint) =
                        mock_wifi_fixture::load_mock_wifi_fixture_from_path(&fixture_path)?;
                    let mgr = DeviceManager::new(
                        Arc::new(crate::usb::mock::MockUsbBackend::new()),
                        CatalogStore::embedded(),
                        journal,
                        session_cfg,
                    )
                    .with_bluetooth(Arc::new(UnsupportedBtClassicBackend))
                    .with_ble(Arc::new(UnsupportedBleBackend))
                    .with_wifi_state_dir(Arc::new(mock_wifi), &state_dir)
                    .with_selection_state_dir(&state_dir)
                    .with_runtime_status_dir(&state_dir);
                    mgr.set_wifi_uplink_hint(hint);
                    mgr
                } else {
                    DeviceManager::new(backend, CatalogStore::embedded(), journal, session_cfg)
                        .with_bluetooth(bt_backend)
                        .with_ble(ble_backend)
                        .with_default_wifi(&state_dir)
                        .with_selection_state_dir(&state_dir)
                        .with_runtime_status_dir(&state_dir)
                }
            };
            #[cfg(not(feature = "mock-wifi-cli"))]
            let mgr = DeviceManager::new(backend, CatalogStore::embedded(), journal, session_cfg)
                .with_bluetooth(bt_backend)
                .with_ble(ble_backend)
                .with_default_wifi(&state_dir)
                .with_selection_state_dir(&state_dir)
                .with_runtime_status_dir(&state_dir);
            let client = PlatformClient::new(ClientConfig::from_credentials(creds), mgr)?;
            if crate::runtime_status::clear_stale_paused_marker_on_service_start(&state_dir) {
                agent_info!("service", "代理启动，已清理上次异常遗留的暂停标记");
            }
            agent_info!("service", "代理已启动，等待连接平台");
            let outcome = client.run_with_outcome(shutdown).await?;
            match outcome.reason {
                ClientStopReason::Shutdown => match outcome.wifi_cleanup {
                    crate::wifi::WifiCleanupStatus::Cleaned => {
                        agent_info!("service", "代理已停止 reason=shutdown wifi_cleanup=cleaned");
                        Ok("代理已停止".into())
                    }
                    crate::wifi::WifiCleanupStatus::PendingCleanup { reason } => {
                        agent_warn!(
                            "service",
                            "代理已停止但无线直连清理保留待清理 reason={reason}"
                        );
                        bail!("代理已停止，无线连接保留待清理：{reason}")
                    }
                    crate::wifi::WifiCleanupStatus::Failed { reason } => {
                        agent_error!("service", "代理已停止但无线直连清理失败 reason={reason}");
                        bail!("代理已停止，无线连接清理失败：{reason}")
                    }
                },
                ClientStopReason::Unauthorized(msg) => {
                    agent_error!("service", "代理因认证失败停止 reason={msg}");
                    bail!("{msg}")
                }
                ClientStopReason::ProtocolUnsupported(msg) => {
                    agent_error!("service", "代理因协议版本不兼容停止 reason={msg}");
                    bail!("{msg}")
                }
                ClientStopReason::UninstallRequested(_) => {
                    uninstall_from_running_agent(&state_dir, false)?;
                    Ok("代理已卸载".into())
                }
            }
        }
        Command::Setup {
            server,
            code,
            state_dir,
            ca_cert,
            allow_insecure_lan,
            select_all,
            select,
            deselect,
            replace_selection,
            add_wifi_ssid,
            add_wifi_model,
            stop_service,
            no_service,
            #[cfg(feature = "mock-wifi-cli")]
            mock_wifi_fixture,
        } => {
            #[cfg(feature = "mock-wifi-cli")]
            let ctx = {
                let resolved_fixture = mock_wifi_fixture.or_else(|| {
                    std::env::var_os(mock_wifi_fixture::MOCK_WIFI_FIXTURE_ENV)
                        .filter(|v| !v.is_empty())
                        .map(PathBuf::from)
                });
                if let Some(fixture_path) = resolved_fixture {
                    let (mock_wifi, hint) =
                        mock_wifi_fixture::load_mock_wifi_fixture_from_path(&fixture_path)?;
                    setup::SetupContext {
                        usb: Arc::new(crate::usb::mock::MockUsbBackend::new()),
                        bt: Arc::new(UnsupportedBtClassicBackend),
                        ble: Arc::new(UnsupportedBleBackend),
                        wifi: Arc::new(mock_wifi),
                        wifi_uplink_hint: Some(hint),
                    }
                } else {
                    setup::SetupContext {
                        usb: backend,
                        bt: bt_backend,
                        ble: ble_backend,
                        wifi: crate::wifi::default_wifi_backend_for_state_dir(&state_dir),
                        wifi_uplink_hint: None,
                    }
                }
            };
            #[cfg(not(feature = "mock-wifi-cli"))]
            let ctx = setup::SetupContext {
                usb: backend,
                bt: bt_backend,
                ble: ble_backend,
                wifi: crate::wifi::default_wifi_backend_for_state_dir(&state_dir),
                wifi_uplink_hint: None,
            };
            let mut term_io = setup_io::TerminalSetupIo::with_shutdown(shutdown);
            let svc = setup_service::SystemSetupServiceController;
            setup::run_setup_with(
                setup::SetupOptions {
                    server,
                    code,
                    state_dir,
                    ca_cert,
                    allow_insecure_lan,
                    select_all,
                    select,
                    deselect,
                    replace_selection,
                    add_wifi_ssid,
                    add_wifi_model,
                    stop_service,
                    no_service,
                },
                ctx,
                &mut term_io,
                &svc,
            )
            .await?;
            Ok(String::new())
        }
        Command::Install {
            server,
            code,
            state_dir,
            ca_cert,
            allow_insecure_lan,
        } => {
            install_service(InstallOptions {
                server,
                code,
                state_dir,
                ca_cert,
                allow_insecure_lan,
            })
            .await
        }
        Command::Uninstall {
            state_dir,
            from_service,
        } => uninstall_service(UninstallOptions {
            state_dir,
            from_service,
        }),
        Command::Logs { state_dir, lines } => read_cli_logs(state_dir.as_deref(), lines),
        Command::WifiDiag(sub) => wifi_diag::execute_wifi_diag(sub).await,
        Command::Licenses => Ok(crate::licenses::combined_text()),
    }
}

/// Returns the state directory that should be checked for a stale `.setup-paused-service` marker
/// before executing `cmd`, honoring explicit `--state-dir` arguments instead of hardcoding the
/// default service state directory.
pub fn recovery_state_dir_for_command(cmd: &Command) -> Option<PathBuf> {
    match cmd {
        Command::Uninstall { .. }
        | Command::Help
        | Command::Version
        | Command::Licenses
        | Command::Setup { .. }
        | Command::WifiDiag(WifiDiagCommand::Help) => None,
        Command::Run { state_dir, .. }
        | Command::Enroll { state_dir, .. }
        | Command::Install { state_dir, .. }
        | Command::WifiDiag(
            WifiDiagCommand::Status { state_dir, .. }
            | WifiDiagCommand::Scan { state_dir, .. }
            | WifiDiagCommand::TestConnect { state_dir, .. }
            | WifiDiagCommand::Recover { state_dir, .. },
        ) => Some(state_dir.clone()),
        Command::Logs {
            state_dir: Some(dir),
            ..
        } => Some(dir.clone()),
        Command::List { .. }
        | Command::Probe { .. }
        | Command::SendFile { .. }
        | Command::SwitchEditorLite { .. }
        | Command::Logs {
            state_dir: None, ..
        } => Some(default_service_state_dir()),
    }
}

/// Returns `true` when existing credentials exist in either the default service or user state dir.
pub fn is_agent_configured() -> bool {
    let service_dir = default_service_state_dir();
    if StateStore::new(&service_dir).credentials_path().is_file() {
        return true;
    }
    let user_dir = default_state_dir();
    user_dir != service_dir && StateStore::new(&user_dir).credentials_path().is_file()
}

fn read_cli_logs(explicit_state_dir: Option<&std::path::Path>, lines: usize) -> Result<String> {
    if let Some(dir) = explicit_state_dir {
        return Ok(read_recent_logs(dir, lines)?.unwrap_or_else(|| "暂无日志".into()));
    }
    let service_dir = default_service_state_dir();
    if let Some(logs) = read_recent_logs(&service_dir, lines)? {
        return Ok(logs);
    }
    let user_dir = default_state_dir();
    if user_dir != service_dir
        && let Some(logs) = read_recent_logs(&user_dir, lines)?
    {
        return Ok(logs);
    }
    Ok("暂无日志".into())
}

async fn resolve_cli_transport(
    mgr: &DeviceManager,
    explicit: Option<TransportKind>,
    device_key: &str,
) -> TransportKind {
    if let Some(transport) = explicit {
        return transport;
    }
    if mgr
        .list_devices()
        .await
        .is_ok_and(|devs| devs.iter().any(|d| d.summary.device_key == device_key))
    {
        return TransportKind::Usb;
    }
    if mgr.has_bluetooth()
        && mgr.bt_backend().enumerate_paired().await.is_ok_and(|devs| {
            devs.iter()
                .any(|d| d.device_key.eq_ignore_ascii_case(device_key))
        })
    {
        return TransportKind::BtClassic;
    }
    if mgr.has_ble()
        && mgr
            .ble_backend()
            .enumerate_paired()
            .await
            .is_ok_and(|devs| {
                devs.iter()
                    .any(|d| d.device_key.eq_ignore_ascii_case(device_key))
            })
    {
        return TransportKind::Ble;
    }
    TransportKind::Usb
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
