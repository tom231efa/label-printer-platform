//! Real-machine Wi-Fi Direct diagnostic subcommand (`lp-agent wifi-diag`).
//!
//! Designed for safe, step-by-step verification on Windows 11 hosts:
//! - `status`: strictly read-only inspection of Wi-Fi adapters, authoritative roles, link state,
//!   system IPv4 default routes, DNS baseline, Windows location permission status, and pending
//!   recovery snapshots.
//! - `scan`: bounded AP scan on a non-uplink secondary Wi-Fi adapter (refuses primary uplink).
//! - `test-connect`: connects a non-uplink secondary Wi-Fi adapter directly by known SSID (without
//!   scanning), audits IPv4/default-route/DNS pollution during the connection, disconnects and
//!   restores the NIC, and re-verifies full restoration against the pre-connect baseline.
//!   Passphrases are read exclusively from `--password-file` (plaintext CLI flags are rejected and
//!   passphrases never appear in logs, errors, or stdout).
//! - `recover`: executes leftover state recovery (`wifi_nic_restore.json`) and reports the outcome.

#[cfg(any(windows, test))]
#[path = "wifi_diag_ops.rs"]
mod ops;
#[cfg(any(windows, test))]
#[path = "wifi_diag_report.rs"]
mod report;

use crate::state::default_state_dir;
#[cfg(test)]
use crate::wifi::{
    UplinkHint, WifiDirectBackend, WifiInterfaceInfo,
    windows_ip::{
        DefaultRouteEntry, HostNetAuditPoint, LocationConsentState, WindowsNicRestoreStore,
    },
};
use anyhow::{Context, Result, bail, ensure};
#[cfg(any(windows, test))]
use lp_agent_proto::SecretPassphrase;
use lp_agent_proto::WifiSecurityKind;
#[cfg(any(windows, test))]
pub(crate) use ops::DiagHostInspector;
#[cfg(test)]
pub(crate) use ops::run_wifi_diag_with;
#[cfg(test)]
pub(crate) use report::{DiagInterfaceRow, LiveLocationProbe, basic_interface_row};
use std::path::PathBuf;
#[cfg(any(windows, test))]
use std::{
    fs,
    path::Path,
    sync::atomic::{Ordering, compiler_fence},
};
#[cfg(test)]
use std::{net::Ipv4Addr, time::Duration};

const DEFAULT_SCAN_TIMEOUT_MS: u64 = 6_000;
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 25;

/// Parsed `lp-agent wifi-diag` subcommands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WifiDiagCommand {
    Help,
    Status {
        state_dir: PathBuf,
        json: bool,
    },
    Scan {
        nic: String,
        state_dir: PathBuf,
        timeout_ms: u64,
        json: bool,
    },
    TestConnect {
        nic: String,
        ssid: String,
        bssid: Option<String>,
        security: WifiSecurityKind,
        password_file: Option<PathBuf>,
        timeout_secs: u64,
        state_dir: PathBuf,
        json: bool,
    },
    Recover {
        state_dir: PathBuf,
        json: bool,
    },
}

/// Concise Chinese help text for `lp-agent wifi-diag`.
pub fn wifi_diag_help_text() -> &'static str {
    "\
lp-agent wifi-diag — 无线直连实机诊断工具

用法：
  lp-agent wifi-diag status [--state-dir <目录>] [--json]
  lp-agent wifi-diag scan --nic <网卡ID或名称> [--timeout-ms <毫秒>] [--state-dir <目录>] [--json]
  lp-agent wifi-diag test-connect --nic <网卡ID或名称> --ssid <网络名> [--security open|wpa2] [--password-file <密码文件>] [--bssid <MAC>] [--timeout-secs <秒>] [--state-dir <目录>] [--json]
  lp-agent wifi-diag recover [--state-dir <目录>] [--json]

安全约束：
  - 严禁对主上行网卡执行扫描或连接；所有写操作均先校验并拒绝主上行网卡。
  - 严禁通过命令行明文传入密码（如 --password/--psk）；WPA2 密码只能通过 --password-file 读取，且绝不输出或记录。"
}

/// Parses arguments following `lp-agent wifi-diag`.
pub fn parse_wifi_diag(args: &[String]) -> Result<WifiDiagCommand> {
    let Some(sub) = args.first() else {
        return Ok(WifiDiagCommand::Help);
    };
    match sub.as_str() {
        "-h" | "--help" | "help" => Ok(WifiDiagCommand::Help),
        "status" => parse_status(&args[1..]),
        "scan" => parse_scan(&args[1..]),
        "test-connect" => parse_test_connect(&args[1..]),
        "recover" => parse_recover(&args[1..]),
        other => bail!("未知 wifi-diag 子命令：{other}（可选：status|scan|test-connect|recover）"),
    }
}

fn reject_plaintext_password_flag(arg: &str) -> Result<()> {
    let lower = arg.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "--password" | "--passphrase" | "--psk" | "-p"
    ) || lower.starts_with("--password=")
        || lower.starts_with("--passphrase=")
        || lower.starts_with("--psk=")
    {
        bail!("安全限制：禁止通过命令行参数传入明文密码，请改用 --password-file <路径>");
    }
    Ok(())
}

fn parse_status(args: &[String]) -> Result<WifiDiagCommand> {
    let mut state_dir = default_state_dir();
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        reject_plaintext_password_flag(&args[i])?;
        match args[i].as_str() {
            "-h" | "--help" => return Ok(WifiDiagCommand::Help),
            "--json" => json = true,
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少 --state-dir 参数值")?);
            }
            other => bail!("未知参数：{other}"),
        }
        i += 1;
    }
    Ok(WifiDiagCommand::Status { state_dir, json })
}

fn parse_scan(args: &[String]) -> Result<WifiDiagCommand> {
    let mut nic: Option<String> = None;
    let mut state_dir = default_state_dir();
    let mut timeout_ms = DEFAULT_SCAN_TIMEOUT_MS;
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        reject_plaintext_password_flag(&args[i])?;
        match args[i].as_str() {
            "-h" | "--help" => return Ok(WifiDiagCommand::Help),
            "--json" => json = true,
            "--nic" => {
                i += 1;
                nic = Some(args.get(i).context("缺少 --nic 参数值")?.clone());
            }
            "--timeout-ms" => {
                i += 1;
                let v = args.get(i).context("缺少 --timeout-ms 参数值")?;
                timeout_ms = v.parse::<u64>().context("--timeout-ms 须为正整数")?;
                ensure!(timeout_ms >= 500, "--timeout-ms 至少为 500");
            }
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少 --state-dir 参数值")?);
            }
            other => bail!("未知参数：{other}"),
        }
        i += 1;
    }
    let nic = nic
        .filter(|s| !s.trim().is_empty())
        .context("请指定 --nic <网卡ID或名称>")?;
    Ok(WifiDiagCommand::Scan {
        nic,
        state_dir,
        timeout_ms,
        json,
    })
}

fn parse_test_connect(args: &[String]) -> Result<WifiDiagCommand> {
    let mut nic: Option<String> = None;
    let mut ssid: Option<String> = None;
    let mut bssid: Option<String> = None;
    let mut security: Option<WifiSecurityKind> = None;
    let mut password_file: Option<PathBuf> = None;
    let mut timeout_secs = DEFAULT_CONNECT_TIMEOUT_SECS;
    let mut state_dir = default_state_dir();
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        reject_plaintext_password_flag(&args[i])?;
        match args[i].as_str() {
            "-h" | "--help" => return Ok(WifiDiagCommand::Help),
            "--json" => json = true,
            "--nic" => {
                i += 1;
                nic = Some(args.get(i).context("缺少 --nic 参数值")?.clone());
            }
            "--ssid" => {
                i += 1;
                ssid = Some(args.get(i).context("缺少 --ssid 参数值")?.clone());
            }
            "--bssid" => {
                i += 1;
                bssid = Some(args.get(i).context("缺少 --bssid 参数值")?.clone());
            }
            "--security" => {
                i += 1;
                let v = args.get(i).context("缺少 --security 参数值")?;
                security = Some(parse_security_flag(v)?);
            }
            "--password-file" => {
                i += 1;
                password_file = Some(PathBuf::from(
                    args.get(i).context("缺少 --password-file 参数值")?,
                ));
            }
            "--timeout-secs" => {
                i += 1;
                let v = args.get(i).context("缺少 --timeout-secs 参数值")?;
                timeout_secs = v.parse::<u64>().context("--timeout-secs 须为正整数")?;
                ensure!(
                    (3..=120).contains(&timeout_secs),
                    "--timeout-secs 须在 3 到 120 之间"
                );
            }
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少 --state-dir 参数值")?);
            }
            other => bail!("未知参数：{other}"),
        }
        i += 1;
    }

    let nic = nic
        .filter(|s| !s.trim().is_empty())
        .context("请指定 --nic <网卡ID或名称>")?;
    let ssid = ssid
        .filter(|s| !s.is_empty())
        .context("请指定 --ssid <网络名>")?;
    let resolved_security = match (security, password_file.is_some()) {
        (Some(WifiSecurityKind::Open), true) => bail!("开放网络无需指定 --password-file"),
        (Some(WifiSecurityKind::Wpa2Psk), false) => {
            bail!("WPA2 网络请通过 --password-file <路径> 提供密码文件")
        }
        (Some(sec), _) => sec,
        (None, true) => WifiSecurityKind::Wpa2Psk,
        (None, false) => WifiSecurityKind::Open,
    };

    Ok(WifiDiagCommand::TestConnect {
        nic,
        ssid,
        bssid,
        security: resolved_security,
        password_file,
        timeout_secs,
        state_dir,
        json,
    })
}

fn parse_recover(args: &[String]) -> Result<WifiDiagCommand> {
    let mut state_dir = default_state_dir();
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        reject_plaintext_password_flag(&args[i])?;
        match args[i].as_str() {
            "-h" | "--help" => return Ok(WifiDiagCommand::Help),
            "--json" => json = true,
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少 --state-dir 参数值")?);
            }
            other => bail!("未知参数：{other}"),
        }
        i += 1;
    }
    Ok(WifiDiagCommand::Recover { state_dir, json })
}

fn parse_security_flag(value: &str) -> Result<WifiSecurityKind> {
    match value.trim().to_ascii_lowercase().as_str() {
        "open" | "none" => Ok(WifiSecurityKind::Open),
        "wpa2" | "wpa2-psk" | "wpa2_psk" | "psk" => Ok(WifiSecurityKind::Wpa2Psk),
        other => bail!("不支持的安全模式：{other}（可选：open|wpa2）"),
    }
}

/// Reads a Wi-Fi passphrase from a local file, stripping only trailing CR/LF characters and
/// zeroizing the temporary buffer immediately after wrapping in [`SecretPassphrase`].
#[cfg(any(windows, test))]
pub fn read_passphrase_file(path: &Path) -> Result<SecretPassphrase> {
    let mut raw = fs::read_to_string(path)
        .with_context(|| format!("读取密码文件失败：{}", path.display()))?;
    let trimmed = raw.trim_end_matches(['\r', '\n']);
    let result = if trimmed.is_empty() {
        Err(anyhow::anyhow!("密码文件内容为空：{}", path.display()))
    } else {
        Ok(SecretPassphrase::new(trimmed))
    };
    // SAFETY: `raw` is exclusively owned; zeroing its UTF-8 bytes with zeros leaves valid UTF-8.
    unsafe {
        for byte in raw.as_bytes_mut() {
            std::ptr::write_volatile(byte, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
    drop(raw);
    result
}

/// Executes a parsed `lp-agent wifi-diag` command on the current host.
pub async fn execute_wifi_diag(cmd: WifiDiagCommand) -> Result<String> {
    if matches!(cmd, WifiDiagCommand::Help) {
        return Ok(wifi_diag_help_text().to_owned());
    }
    #[cfg(windows)]
    {
        ops::execute_wifi_diag_windows(cmd).await
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
        bail!("当前平台暂未实现无线直连实机诊断（仅支持 Windows 原生无线后端）")
    }
}

#[cfg(test)]
#[path = "wifi_diag_tests.rs"]
mod tests;
