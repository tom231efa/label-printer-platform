//! `lp-agent` executable entry point.

use lp_agent::{
    ble::default_ble_backend,
    bt::default_bt_classic_backend,
    cli::{self, Command},
    console::{write_stderr_line, write_stdout_line},
    usb::default_usb_backend,
};
use std::process::ExitCode;
use tokio::sync::watch;

#[tokio::main]
async fn main() -> ExitCode {
    lp_agent::crash::install_crash_handlers();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match cli::parse_args_with_default_setup(&args, cli::is_agent_configured()) {
        Ok(cmd) => cmd,
        Err(err) => {
            write_stderr_line(&format!("参数错误：{err}"));
            write_stderr_line("请运行 lp-agent --help 查看用法");
            return ExitCode::from(2);
        }
    };
    let prefer_utf8_on_disk = matches!(
        cmd,
        Command::List { json: true } | Command::Probe { json: true, .. } | Command::Licenses
    );

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        wait_shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    });

    if let Some(recovery_dir) = cli::recovery_state_dir_for_command(&cmd) {
        use lp_agent::cli::setup_service::{SetupServiceController, SystemSetupServiceController};
        let svc = SystemSetupServiceController;
        let _ = lp_agent::cli::setup_service::recover_stale_paused_service(&recovery_dir, &svc);
        if let Some(svc_dir) = svc.service_state_dir()
            && svc_dir != recovery_dir
        {
            let _ = lp_agent::cli::setup_service::recover_stale_paused_service(&svc_dir, &svc);
        }
    }

    match cli::execute_command_with_transports(
        cmd,
        default_usb_backend(),
        default_bt_classic_backend(),
        default_ble_backend(),
        shutdown_rx,
    )
    .await
    {
        Ok(output) => {
            if !output.is_empty() {
                write_stdout_line(&output, prefer_utf8_on_disk);
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            lp_agent::crash::log_fatal_error("cli", &format!("异常退出 reason={err}"));
            write_stderr_line(&format!("执行失败：{err}"));
            ExitCode::FAILURE
        }
    }
}

async fn wait_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        let mut sighup = signal(SignalKind::hangup()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    let _ = s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
            _ = async {
                if let Some(ref mut s) = sighup {
                    let _ = s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
