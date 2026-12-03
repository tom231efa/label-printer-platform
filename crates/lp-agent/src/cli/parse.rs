//! CLI argument parser for `lp-agent` subcommands.

use crate::{
    cli::Command,
    logging::DEFAULT_LOG_VIEW_LINES,
    service::default_service_state_dir,
    session::{ConcurrencyOverrides, parse_limit_str},
    state::default_state_dir,
};
use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::{EpsonEp0Recipient, TransportKind};
use std::path::PathBuf;

/// Concise Chinese help text.
pub fn help_text() -> &'static str {
    "\
lp-agent — 标签打印机代理

用法：
  lp-agent setup [--server <平台地址>] [--code <配对码>] [--state-dir <目录>] [--ca-cert <路径>] [--allow-insecure-lan] [--select-all | --select <[传输:]设备键>] [--deselect <[传输:]设备键>] [--replace-selection] [--add-wifi-ssid <名称>] [--add-wifi-model <机型>] [--stop-service] [--no-service]
                 （省略 --code 或改用环境变量 LP_AGENT_PAIR_CODE 可无回显输入，更安全；直连密码可用 LP_AGENT_WIFI_PASSWORD；跨传输同键设备可写 usb:/bt_classic:/ble:/wifi_direct: 前缀）
  lp-agent install --server <平台地址> --code <配对码> [--state-dir <目录>] [--ca-cert <路径>] [--allow-insecure-lan]
  lp-agent uninstall [--state-dir <目录>]
  lp-agent list [--json]
  lp-agent probe <设备键> [--transport usb|bt_classic|ble] [--timeout-ms <毫秒>] [--ep0-recipient interface|device] [--json]
  lp-agent send-file <设备键> <文件路径> --allow-raw-send [--transport usb|bt_classic|ble] [--timeout-ms <毫秒>]
  lp-agent switch-editor-lite <设备键> [--timeout-ms <毫秒>]
  lp-agent enroll --server <平台地址> --code <配对码> [--state-dir <目录>] [--ca-cert <路径>] [--allow-insecure-lan]
  lp-agent run [--state-dir <目录>] [--ep0-recipient interface|device] [--max-concurrent-total <N|unlimited>] [--max-concurrent-usb <N|unlimited>] [--max-concurrent-bt <N|unlimited>] [--max-concurrent-ble <N|unlimited>] [--max-concurrent-wifi <N|unlimited>] [--service]
  lp-agent logs [--lines <行数>] [--state-dir <目录>]
  lp-agent wifi-diag <status|scan|test-connect|recover> [--help]
  lp-agent licenses
  lp-agent --version | --help"
}

/// Parses CLI arguments (excluding argv[0]), treating empty arguments as [`Command::Help`].
pub fn parse_args<I, S>(args: I) -> Result<Command>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    parse_args_with_default_setup(args, true)
}

/// Parses CLI arguments (excluding argv[0]); enters [`Command::Setup`] automatically when invoked
/// with no arguments on an unconfigured host (`configured == false`).
pub fn parse_args_with_default_setup<I, S>(args: I, configured: bool) -> Result<Command>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    if items.is_empty() {
        if configured {
            return Ok(Command::Help);
        }
        return parse_setup(&[]);
    }
    match items[0].as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "setup" => parse_setup(&items[1..]),
        "install" => parse_install(&items[1..]),
        "uninstall" => parse_uninstall(&items[1..]),
        "list" => parse_list(&items[1..]),
        "probe" => parse_probe(&items[1..]),
        "send-file" => parse_send_file(&items[1..]),
        "switch-editor-lite" => parse_switch_editor_lite(&items[1..]),
        "enroll" => parse_enroll(&items[1..]),
        "run" => parse_run(&items[1..]),
        "logs" => parse_logs(&items[1..]),
        "wifi-diag" => Ok(Command::WifiDiag(crate::cli::wifi_diag::parse_wifi_diag(
            &items[1..],
        )?)),
        "licenses" => parse_licenses(&items[1..]),
        _ => bail!("未知子命令"),
    }
}

fn parse_setup(args: &[String]) -> Result<Command> {
    let mut server: Option<String> = None;
    let mut code: Option<String> = None;
    let mut explicit_state_dir: Option<PathBuf> = None;
    let mut ca_cert: Option<PathBuf> = None;
    let mut allow_insecure_lan = false;
    let mut select_all = false;
    let mut select: Vec<String> = Vec::new();
    let mut deselect: Vec<String> = Vec::new();
    let mut replace_selection = false;
    let mut add_wifi_ssid: Option<String> = None;
    let mut add_wifi_model: Option<String> = None;
    let mut stop_service = false;
    let mut no_service = false;
    #[cfg(feature = "mock-wifi-cli")]
    let mut mock_wifi_fixture: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--server" => {
                i += 1;
                server = Some(args.get(i).context("缺少平台地址")?.clone());
            }
            "--code" => {
                i += 1;
                code = Some(args.get(i).context("缺少配对码")?.clone());
            }
            "--state-dir" => {
                i += 1;
                explicit_state_dir = Some(PathBuf::from(args.get(i).context("缺少状态目录")?));
            }
            "--ca-cert" => {
                i += 1;
                ca_cert = Some(PathBuf::from(args.get(i).context("缺少证书路径")?));
            }
            "--allow-insecure-lan" => allow_insecure_lan = true,
            "--select-all" => select_all = true,
            "--select" => {
                i += 1;
                let raw = args.get(i).context("缺少设备键参数")?;
                let mut added = false;
                for part in raw.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        select.push(trimmed.to_owned());
                        added = true;
                    }
                }
                ensure!(added, "设备键不能为空");
            }
            "--deselect" => {
                i += 1;
                let raw = args.get(i).context("缺少取消选择设备键参数")?;
                let mut added = false;
                for part in raw.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        deselect.push(trimmed.to_owned());
                        added = true;
                    }
                }
                ensure!(added, "设备键不能为空");
            }
            "--replace-selection" => replace_selection = true,
            "--add-wifi-ssid" => {
                i += 1;
                let v = args.get(i).context("缺少无线名称")?.trim().to_owned();
                ensure!(!v.is_empty(), "无线名称不能为空");
                add_wifi_ssid = Some(v);
            }
            "--add-wifi-model" => {
                i += 1;
                let v = args.get(i).context("缺少机型名称")?.trim().to_owned();
                ensure!(!v.is_empty(), "机型名称不能为空");
                add_wifi_model = Some(v);
            }
            "--stop-service" => stop_service = true,
            "--no-service" => no_service = true,
            #[cfg(feature = "mock-wifi-cli")]
            "--mock-wifi-fixture" => {
                i += 1;
                mock_wifi_fixture = Some(PathBuf::from(args.get(i).context("缺少模拟夹具路径")?));
            }
            _ => bail!("未知参数"),
        }
        i += 1;
    }
    ensure!(
        !(select_all && !select.is_empty()),
        "--select-all 与 --select 不能同时使用"
    );
    ensure!(
        !replace_selection || select_all || !select.is_empty() || add_wifi_ssid.is_some(),
        "--replace-selection 需配合 --select、--select-all 或 --add-wifi-ssid 使用"
    );
    ensure!(
        add_wifi_model.is_none() || add_wifi_ssid.is_some(),
        "--add-wifi-model 需配合 --add-wifi-ssid 使用"
    );
    let state_dir = explicit_state_dir.unwrap_or_else(|| {
        if no_service {
            default_state_dir()
        } else {
            default_service_state_dir()
        }
    });
    Ok(Command::Setup {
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
    })
}

fn parse_list(args: &[String]) -> Result<Command> {
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "-h" | "--help" => return Ok(Command::Help),
            _ => bail!("未知参数"),
        }
    }
    Ok(Command::List { json })
}

fn parse_probe(args: &[String]) -> Result<Command> {
    let mut device_key: Option<String> = None;
    let mut transport: Option<TransportKind> = None;
    let mut timeout_ms: Option<u64> = None;
    let mut ep0_recipient = EpsonEp0Recipient::Interface;
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--json" => json = true,
            "--transport" => {
                i += 1;
                let v = args.get(i).context("缺少传输类型参数")?;
                transport = Some(parse_transport_flag(v)?);
            }
            "--timeout-ms" => {
                i += 1;
                let v = args.get(i).context("缺少超时参数")?;
                timeout_ms = Some(v.parse::<u64>().context("超时参数无效")?);
            }
            "--ep0-recipient" => {
                i += 1;
                let v = args.get(i).context("缺少控制目标参数")?;
                ep0_recipient = parse_ep0_recipient(v)?;
            }
            other if other.starts_with('-') => bail!("未知参数"),
            other => {
                ensure!(device_key.is_none(), "多余的位置参数");
                device_key = Some(other.to_owned());
            }
        }
        i += 1;
    }
    let device_key = device_key.context("请指定设备键")?;
    Ok(Command::Probe {
        device_key,
        transport,
        timeout_ms,
        ep0_recipient,
        json,
    })
}

fn parse_send_file(args: &[String]) -> Result<Command> {
    let mut device_key: Option<String> = None;
    let mut transport: Option<TransportKind> = None;
    let mut file: Option<PathBuf> = None;
    let mut allow_raw_send = false;
    let mut timeout_ms: u64 = 30_000;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--allow-raw-send" => allow_raw_send = true,
            "--transport" => {
                i += 1;
                let v = args.get(i).context("缺少传输类型参数")?;
                transport = Some(parse_transport_flag(v)?);
            }
            "--timeout-ms" => {
                i += 1;
                let v = args.get(i).context("缺少超时参数")?;
                timeout_ms = v.parse::<u64>().context("超时参数无效")?;
            }
            other if other.starts_with('-') => bail!("未知参数"),
            other => {
                if device_key.is_none() {
                    device_key = Some(other.to_owned());
                } else if file.is_none() {
                    file = Some(PathBuf::from(other));
                } else {
                    bail!("多余的位置参数");
                }
            }
        }
        i += 1;
    }
    let device_key = device_key.context("请指定设备键")?;
    let file = file.context("请指定文件路径")?;
    Ok(Command::SendFile {
        device_key,
        transport,
        file,
        allow_raw_send,
        timeout_ms,
    })
}

fn parse_switch_editor_lite(args: &[String]) -> Result<Command> {
    let mut device_key: Option<String> = None;
    let mut timeout_ms: Option<u64> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--timeout-ms" => {
                i += 1;
                let v = args.get(i).context("缺少超时参数")?;
                timeout_ms = Some(v.parse::<u64>().context("超时参数无效")?);
            }
            other if other.starts_with('-') => bail!("未知参数"),
            other => {
                ensure!(device_key.is_none(), "多余的位置参数");
                device_key = Some(other.to_owned());
            }
        }
        i += 1;
    }
    let device_key = device_key.context("请指定设备键")?;
    Ok(Command::SwitchEditorLite {
        device_key,
        timeout_ms,
    })
}

fn parse_enroll(args: &[String]) -> Result<Command> {
    let mut server: Option<String> = None;
    let mut code: Option<String> = None;
    let mut state_dir = default_state_dir();
    let mut ca_cert: Option<PathBuf> = None;
    let mut allow_insecure_lan = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--server" => {
                i += 1;
                server = Some(args.get(i).context("缺少平台地址")?.clone());
            }
            "--code" => {
                i += 1;
                code = Some(args.get(i).context("缺少配对码")?.clone());
            }
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少状态目录")?);
            }
            "--ca-cert" => {
                i += 1;
                ca_cert = Some(PathBuf::from(args.get(i).context("缺少证书路径")?));
            }
            "--allow-insecure-lan" => allow_insecure_lan = true,
            _ => bail!("未知参数"),
        }
        i += 1;
    }
    Ok(Command::Enroll {
        server: server.context("请指定平台地址")?,
        code: code.context("请指定配对码")?,
        state_dir,
        ca_cert,
        allow_insecure_lan,
    })
}

fn parse_run(args: &[String]) -> Result<Command> {
    let mut state_dir = default_state_dir();
    let mut ep0_recipient = EpsonEp0Recipient::Interface;
    let mut service = false;
    let mut concurrency = ConcurrencyOverrides::default();
    #[cfg(feature = "mock-wifi-cli")]
    let mut mock_wifi_fixture: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少状态目录")?);
            }
            "--ep0-recipient" => {
                i += 1;
                let v = args.get(i).context("缺少控制目标参数")?;
                ep0_recipient = parse_ep0_recipient(v)?;
            }
            "--max-concurrent-total" => {
                i += 1;
                let v = args.get(i).context("缺少总并发上限参数")?;
                concurrency.total = parse_limit_str(v)?;
            }
            "--max-concurrent-usb" => {
                i += 1;
                let v = args.get(i).context("缺少 USB 并发上限参数")?;
                concurrency.usb = parse_limit_str(v)?;
            }
            "--max-concurrent-bt" => {
                i += 1;
                let v = args.get(i).context("缺少蓝牙并发上限参数")?;
                concurrency.bt_classic = parse_limit_str(v)?;
            }
            "--max-concurrent-ble" => {
                i += 1;
                let v = args.get(i).context("缺少低功耗蓝牙并发上限参数")?;
                concurrency.ble = parse_limit_str(v)?;
            }
            "--max-concurrent-wifi" => {
                i += 1;
                let v = args.get(i).context("缺少无线直连并发上限参数")?;
                concurrency.wifi_direct = parse_limit_str(v)?;
            }
            #[cfg(feature = "mock-wifi-cli")]
            "--mock-wifi-fixture" => {
                i += 1;
                mock_wifi_fixture = Some(PathBuf::from(args.get(i).context("缺少模拟夹具路径")?));
            }
            "--service" => service = true,
            _ => bail!("未知参数"),
        }
        i += 1;
    }
    Ok(Command::Run {
        state_dir,
        ep0_recipient,
        service,
        concurrency,
        #[cfg(feature = "mock-wifi-cli")]
        mock_wifi_fixture,
    })
}

fn parse_install(args: &[String]) -> Result<Command> {
    let mut server: Option<String> = None;
    let mut code: Option<String> = None;
    let mut state_dir = default_service_state_dir();
    let mut ca_cert: Option<PathBuf> = None;
    let mut allow_insecure_lan = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--server" => {
                i += 1;
                server = Some(args.get(i).context("缺少平台地址")?.clone());
            }
            "--code" => {
                i += 1;
                code = Some(args.get(i).context("缺少配对码")?.clone());
            }
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少状态目录")?);
            }
            "--ca-cert" => {
                i += 1;
                ca_cert = Some(PathBuf::from(args.get(i).context("缺少证书路径")?));
            }
            "--allow-insecure-lan" => allow_insecure_lan = true,
            _ => bail!("未知参数"),
        }
        i += 1;
    }
    Ok(Command::Install {
        server: server.context("请指定平台地址")?,
        code,
        state_dir,
        ca_cert,
        allow_insecure_lan,
    })
}

fn parse_uninstall(args: &[String]) -> Result<Command> {
    let mut state_dir = default_service_state_dir();
    let mut from_service = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).context("缺少状态目录")?);
            }
            "--from-service" => from_service = true,
            _ => bail!("未知参数"),
        }
        i += 1;
    }
    Ok(Command::Uninstall {
        state_dir,
        from_service,
    })
}

fn parse_logs(args: &[String]) -> Result<Command> {
    let mut state_dir: Option<PathBuf> = None;
    let mut lines: usize = DEFAULT_LOG_VIEW_LINES;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--state-dir" => {
                i += 1;
                state_dir = Some(PathBuf::from(args.get(i).context("缺少状态目录")?));
            }
            "--lines" | "-n" => {
                i += 1;
                let v = args.get(i).context("缺少行数参数")?;
                let parsed = v.parse::<usize>().context("行数参数无效")?;
                ensure!(parsed > 0, "行数须为正整数");
                lines = parsed;
            }
            _ => bail!("未知参数"),
        }
        i += 1;
    }
    Ok(Command::Logs { state_dir, lines })
}

fn parse_licenses(args: &[String]) -> Result<Command> {
    match args.first().map(String::as_str) {
        None => Ok(Command::Licenses),
        Some("-h" | "--help") => Ok(Command::Help),
        Some(_) => bail!("未知参数"),
    }
}

fn parse_ep0_recipient(raw: &str) -> Result<EpsonEp0Recipient> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "interface" => Ok(EpsonEp0Recipient::Interface),
        "device" => Ok(EpsonEp0Recipient::Device),
        _ => bail!("控制目标须为 interface 或 device"),
    }
}

fn parse_transport_flag(raw: &str) -> Result<TransportKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "usb" => Ok(TransportKind::Usb),
        "bt_classic" | "bt" => Ok(TransportKind::BtClassic),
        "ble" => Ok(TransportKind::Ble),
        _ => bail!("传输类型须为 usb、bt_classic 或 ble"),
    }
}
