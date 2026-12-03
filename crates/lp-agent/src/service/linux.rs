//! Linux background service planning & execution: systemd system unit, path-activated root
//! uninstaller (preserving least-privilege `User=lp-agent`), and vendor-whitelisted udev rules.

use crate::service::{
    CommandRunner, CommandSpec, FileWriteSpec, SERVICE_NAME, UNINSTALL_TRIGGER_FILE,
    paths_refer_to_same_file,
};
use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const LINUX_SERVICE_USER: &str = "lp-agent";
pub const LINUX_USB_GROUP: &str = "lp";
pub const LINUX_BLUETOOTH_GROUP: &str = "bluetooth";
pub const LINUX_SERVICE_UNIT_NAME: &str = "lp-agent.service";
pub const LINUX_UNINSTALL_PATH_NAME: &str = "lp-agent-uninstall.path";
pub const LINUX_UNINSTALL_SERVICE_NAME: &str = "lp-agent-uninstall.service";
pub const LINUX_UDEV_RULES_NAME: &str = "70-lp-agent.rules";
pub const LINUX_DBUS_POLICY_NAME: &str = "lp-agent-bluetooth.conf";
pub const LINUX_POLKIT_RULES_NAME: &str = "50-lp-agent-networkmanager.rules";

const EMBEDDED_UDEV_RULES: &str = include_str!("../../deploy/70-lp-agent.rules");
const EMBEDDED_DBUS_POLICY: &str = include_str!("../../deploy/lp-agent-bluetooth.conf");
const EMBEDDED_POLKIT_RULES: &str = include_str!("../../deploy/50-lp-agent-networkmanager.rules");

/// All filesystem paths managed by Linux install/uninstall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxPaths {
    pub binary_path: PathBuf,
    pub service_unit: PathBuf,
    pub uninstall_path_unit: PathBuf,
    pub uninstall_service_unit: PathBuf,
    pub udev_rules: PathBuf,
    pub dbus_policy: PathBuf,
    pub polkit_rules: PathBuf,
    pub state_dir: PathBuf,
    pub legacy_config_dir: PathBuf,
}

impl LinuxPaths {
    pub fn system(state_dir: &Path) -> Self {
        Self::under_root(Path::new("/"), state_dir)
    }

    /// Resolves all managed paths under an arbitrary root directory (for safe, isolated tests).
    pub fn under_root(root: &Path, state_dir: &Path) -> Self {
        let relative_state = state_dir
            .strip_prefix("/")
            .map(|rel| root.join(rel))
            .unwrap_or_else(|_| state_dir.to_path_buf());
        Self {
            binary_path: root.join("usr/local/bin").join(SERVICE_NAME),
            service_unit: root
                .join("etc/systemd/system")
                .join(LINUX_SERVICE_UNIT_NAME),
            uninstall_path_unit: root
                .join("etc/systemd/system")
                .join(LINUX_UNINSTALL_PATH_NAME),
            uninstall_service_unit: root
                .join("etc/systemd/system")
                .join(LINUX_UNINSTALL_SERVICE_NAME),
            udev_rules: root.join("etc/udev/rules.d").join(LINUX_UDEV_RULES_NAME),
            dbus_policy: root
                .join("etc/dbus-1/system.d")
                .join(LINUX_DBUS_POLICY_NAME),
            polkit_rules: root
                .join("etc/polkit-1/rules.d")
                .join(LINUX_POLKIT_RULES_NAME),
            state_dir: relative_state,
            legacy_config_dir: root.join("etc").join(SERVICE_NAME),
        }
    }
}

/// Complete declarative Linux install plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxInstallPlan {
    pub copy_binary: Option<(PathBuf, PathBuf)>,
    pub files: Vec<FileWriteSpec>,
    pub state_dir: PathBuf,
    pub commands: Vec<CommandSpec>,
}

/// Complete declarative Linux uninstall plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxUninstallPlan {
    pub pre_remove_commands: Vec<CommandSpec>,
    pub remove_files: Vec<PathBuf>,
    pub state_dir: PathBuf,
    pub remove_empty_dirs: Vec<PathBuf>,
    pub post_remove_commands: Vec<CommandSpec>,
}

/// Returns the vendor-whitelisted Linux udev rules embedded from `deploy/70-lp-agent.rules`.
pub fn embedded_udev_rules() -> &'static str {
    EMBEDDED_UDEV_RULES
}

/// Returns the least-privilege D-Bus BlueZ policy embedded from `deploy/lp-agent-bluetooth.conf`.
pub fn embedded_dbus_policy() -> &'static str {
    EMBEDDED_DBUS_POLICY
}

/// Returns the least-privilege NetworkManager polkit rule embedded from
/// `deploy/50-lp-agent-networkmanager.rules`.
pub fn embedded_polkit_rules() -> &'static str {
    EMBEDDED_POLKIT_RULES
}

/// Renders the hardened `lp-agent.service` systemd unit.
pub fn render_service_unit(binary_path: &Path, state_dir: &Path) -> String {
    let bin = binary_path.display();
    let state = state_dir.display();
    format!(
        "\
[Unit]
Description=Label Printer Local Agent
After=network-online.target bluetooth.target NetworkManager.service
Wants=network-online.target

[Service]
Type=simple
User={LINUX_SERVICE_USER}
Group={LINUX_USB_GROUP}
StateDirectory={SERVICE_NAME}
StateDirectoryMode=0700
ExecStart={bin} run --state-dir {state}
Restart=on-failure
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true
ReadWritePaths={state}

[Install]
WantedBy=multi-user.target
"
    )
}

/// Renders `lp-agent-uninstall.path`, watching the agent-writable trigger file inside `state_dir`.
pub fn render_uninstall_path_unit(state_dir: &Path) -> String {
    let trigger = state_dir.join(UNINSTALL_TRIGGER_FILE);
    format!(
        "\
[Unit]
Description=Watch for Label Printer Local Agent remote uninstall trigger

[Path]
PathExists={}

[Install]
WantedBy=multi-user.target
",
        trigger.display()
    )
}

/// Renders `lp-agent-uninstall.service`, a fixed-command root oneshot that cleans up the agent
/// without granting any elevated privilege to the running `lp-agent` daemon.
pub fn render_uninstall_service_unit(binary_path: &Path, state_dir: &Path) -> String {
    format!(
        "\
[Unit]
Description=Uninstall Label Printer Local Agent

[Service]
Type=oneshot
ExecStart={} uninstall --state-dir {} --from-service
",
        binary_path.display(),
        state_dir.display()
    )
}

/// Builds a pure, deterministic Linux install plan for testing or execution.
#[allow(clippy::too_many_arguments)]
pub fn build_install_plan(
    paths: &LinuxPaths,
    current_exe: &Path,
    already_installed: bool,
    lp_group_exists: bool,
    bluetooth_group_exists: bool,
    agent_user_exists: bool,
    nologin_shell: &str,
) -> LinuxInstallPlan {
    let copy_binary = if paths_refer_to_same_file(current_exe, &paths.binary_path) {
        None
    } else {
        Some((current_exe.to_path_buf(), paths.binary_path.clone()))
    };

    let files = vec![
        FileWriteSpec {
            path: paths.udev_rules.clone(),
            content: embedded_udev_rules().to_owned(),
            mode: 0o644,
        },
        FileWriteSpec {
            path: paths.dbus_policy.clone(),
            content: embedded_dbus_policy().to_owned(),
            mode: 0o644,
        },
        FileWriteSpec {
            path: paths.polkit_rules.clone(),
            content: embedded_polkit_rules().to_owned(),
            mode: 0o644,
        },
        FileWriteSpec {
            path: paths.service_unit.clone(),
            content: render_service_unit(&paths.binary_path, &paths.state_dir),
            mode: 0o644,
        },
        FileWriteSpec {
            path: paths.uninstall_path_unit.clone(),
            content: render_uninstall_path_unit(&paths.state_dir),
            mode: 0o644,
        },
        FileWriteSpec {
            path: paths.uninstall_service_unit.clone(),
            content: render_uninstall_service_unit(&paths.binary_path, &paths.state_dir),
            mode: 0o644,
        },
    ];

    let mut commands = Vec::new();
    if !lp_group_exists {
        commands.push(CommandSpec::new("groupadd", ["--system", LINUX_USB_GROUP]));
    }
    if !agent_user_exists {
        commands.push(CommandSpec::new(
            "useradd",
            [
                "--system",
                "--no-create-home",
                "--shell",
                nologin_shell,
                "--gid",
                LINUX_USB_GROUP,
                LINUX_SERVICE_USER,
            ],
        ));
    }
    if bluetooth_group_exists {
        commands.push(CommandSpec::best_effort(
            "usermod",
            ["-aG", LINUX_BLUETOOTH_GROUP, LINUX_SERVICE_USER],
        ));
    }
    commands.push(CommandSpec::new(
        "chown",
        [
            "-R",
            &format!("{LINUX_SERVICE_USER}:{LINUX_USB_GROUP}"),
            &paths.state_dir.display().to_string(),
        ],
    ));
    commands.push(CommandSpec::best_effort(
        "udevadm",
        ["control", "--reload-rules"],
    ));
    commands.push(CommandSpec::best_effort(
        "udevadm",
        ["trigger", "--subsystem-match=usb"],
    ));
    commands.push(CommandSpec::best_effort("systemctl", ["reload", "dbus"]));
    commands.push(CommandSpec::new("systemctl", ["daemon-reload"]));
    commands.push(CommandSpec::new(
        "systemctl",
        ["enable", "--now", LINUX_UNINSTALL_PATH_NAME],
    ));
    if already_installed {
        commands.push(CommandSpec::new(
            "systemctl",
            ["enable", LINUX_SERVICE_UNIT_NAME],
        ));
        commands.push(CommandSpec::new(
            "systemctl",
            ["restart", LINUX_SERVICE_UNIT_NAME],
        ));
    } else {
        commands.push(CommandSpec::new(
            "systemctl",
            ["enable", "--now", LINUX_SERVICE_UNIT_NAME],
        ));
    }

    LinuxInstallPlan {
        copy_binary,
        files,
        state_dir: paths.state_dir.clone(),
        commands,
    }
}

/// Probes the live Linux system to assemble an install plan.
#[cfg(target_os = "linux")]
pub fn build_system_install_plan(paths: &LinuxPaths, current_exe: &Path) -> LinuxInstallPlan {
    let already_installed = paths.service_unit.exists();
    let lp_group_exists = command_succeeds("getent", &["group", LINUX_USB_GROUP]);
    let bluetooth_group_exists = command_succeeds("getent", &["group", LINUX_BLUETOOTH_GROUP]);
    let agent_user_exists = command_succeeds("id", &["-u", LINUX_SERVICE_USER]);
    let nologin_shell = detect_nologin_shell();
    build_install_plan(
        paths,
        current_exe,
        already_installed,
        lp_group_exists,
        bluetooth_group_exists,
        agent_user_exists,
        nologin_shell,
    )
}

/// Builds a pure, deterministic Linux uninstall plan.
pub fn build_uninstall_plan(paths: &LinuxPaths) -> LinuxUninstallPlan {
    LinuxUninstallPlan {
        pre_remove_commands: vec![
            CommandSpec::best_effort("systemctl", ["disable", "--now", LINUX_UNINSTALL_PATH_NAME]),
            CommandSpec::best_effort("systemctl", ["disable", "--now", LINUX_SERVICE_UNIT_NAME]),
        ],
        remove_files: vec![
            paths.service_unit.clone(),
            paths.uninstall_path_unit.clone(),
            paths.uninstall_service_unit.clone(),
            paths.udev_rules.clone(),
            paths.dbus_policy.clone(),
            paths.polkit_rules.clone(),
            paths.binary_path.clone(),
        ],
        state_dir: paths.state_dir.clone(),
        remove_empty_dirs: vec![paths.legacy_config_dir.clone()],
        post_remove_commands: vec![
            CommandSpec::best_effort("udevadm", ["control", "--reload-rules"]),
            CommandSpec::best_effort("udevadm", ["trigger", "--subsystem-match=usb"]),
            CommandSpec::best_effort("systemctl", ["reload", "dbus"]),
            CommandSpec::best_effort("systemctl", ["daemon-reload"]),
        ],
    }
}

/// Executes a Linux install plan against the filesystem and command runner.
pub fn execute_install_plan(plan: &LinuxInstallPlan, runner: &dyn CommandRunner) -> Result<()> {
    if let Some((src, dst)) = &plan.copy_binary {
        install_binary_atomic(src, dst)?;
    }

    fs::create_dir_all(&plan.state_dir)
        .with_context(|| format!("创建状态目录失败: {}", plan.state_dir.display()))?;
    set_unix_mode(&plan.state_dir, 0o700)?;

    for file in &plan.files {
        if let Some(parent) = file.path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建目录失败: {}", parent.display()))?;
        }
        fs::write(&file.path, file.content.as_bytes())
            .with_context(|| format!("写入文件失败: {}", file.path.display()))?;
        set_unix_mode(&file.path, file.mode)?;
    }

    for cmd in &plan.commands {
        runner.run(cmd)?;
    }
    Ok(())
}

/// Executes a Linux uninstall plan against the filesystem and command runner.
pub fn execute_uninstall_plan(plan: &LinuxUninstallPlan, runner: &dyn CommandRunner) -> Result<()> {
    execute_uninstall_plan_with_cleanup(plan, runner, |state_dir| {
        crate::service::clear_local_state_files(state_dir);
        false
    })
}

/// Executes a Linux uninstall plan, running `cleanup_state_dir` after stopping services and
/// before removing unit files and the state directory.
///
/// Deletes managed files one by one (never recursively) and removes `plan.state_dir` only when
/// empty. When `cleanup_state_dir` returns `true` (indicating Wi-Fi Direct NIC recovery failed
/// closed and `wifi_nic_restore.json` was intentionally preserved), a non-empty `state_dir` is
/// kept without failing uninstall.
pub(crate) fn execute_uninstall_plan_with_cleanup<F>(
    plan: &LinuxUninstallPlan,
    runner: &dyn CommandRunner,
    cleanup_state_dir: F,
) -> Result<()>
where
    F: FnOnce(&Path) -> bool,
{
    for cmd in &plan.pre_remove_commands {
        runner.run(cmd)?;
    }

    let preserve_wifi_restore = cleanup_state_dir(&plan.state_dir);

    for path in &plan.remove_files {
        if path.exists() || path.symlink_metadata().is_ok() {
            fs::remove_file(path).with_context(|| format!("删除文件失败: {}", path.display()))?;
        }
    }

    if plan.state_dir.exists() {
        match fs::remove_dir(&plan.state_dir) {
            Ok(()) => {}
            Err(err)
                if preserve_wifi_restore || err.kind() == std::io::ErrorKind::DirectoryNotEmpty =>
            {
                crate::agent_warn!(
                    "uninstall",
                    "状态目录仍有保留文件，跳过删除目录 state_dir={} preserve_wifi_restore={} reason={err}",
                    plan.state_dir.display(),
                    preserve_wifi_restore
                );
            }
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("删除状态目录失败: {}", plan.state_dir.display()));
            }
        }
    }

    for dir in &plan.remove_empty_dirs {
        if dir.is_dir() {
            let _ = fs::remove_dir(dir);
        }
    }

    for cmd in &plan.post_remove_commands {
        runner.run(cmd)?;
    }
    Ok(())
}

/// Parses the effective UID from Linux `/proc/self/status` contents.
pub fn parse_euid_from_proc_status(status: &str) -> Option<u32> {
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let mut fields = rest.split_whitespace();
            let _real = fields.next()?;
            let effective = fields.next()?;
            return effective.parse::<u32>().ok();
        }
    }
    None
}

#[cfg(target_os = "linux")]
pub fn current_euid() -> Option<u32> {
    let raw = fs::read_to_string("/proc/self/status").ok()?;
    parse_euid_from_proc_status(&raw)
}

/// Queries the installed systemd `lp-agent.service` unit for its actual `--state-dir` path
/// without requiring root privileges.
#[cfg(target_os = "linux")]
pub fn query_installed_service_state_dir() -> Option<PathBuf> {
    query_installed_service_state_dir_checked().ok()
}

/// Positively resolves the installed systemd `lp-agent.service` state directory, failing closed
/// when neither `systemctl show` nor the unit file can be read.
#[cfg(target_os = "linux")]
pub fn query_installed_service_state_dir_checked() -> Result<PathBuf> {
    if let Ok(out) = std::process::Command::new("systemctl")
        .args([
            "show",
            "-p",
            "ExecStart",
            "--value",
            LINUX_SERVICE_UNIT_NAME,
        ])
        .output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if !stdout.trim().is_empty() {
            return Ok(
                crate::service::parse_state_dir_from_service_cmdline(&stdout)
                    .unwrap_or_else(crate::service::default_service_state_dir),
            );
        }
    }
    let unit_path = Path::new("/etc/systemd/system").join(LINUX_SERVICE_UNIT_NAME);
    if let Ok(content) = fs::read_to_string(unit_path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("ExecStart=") {
                return Ok(
                    crate::service::parse_state_dir_from_service_cmdline(trimmed)
                        .unwrap_or_else(crate::service::default_service_state_dir),
                );
            }
        }
    }
    anyhow::bail!("无法确认服务目录，未停止服务")
}

#[cfg(target_os = "linux")]
fn command_succeeds(program: &str, args: &[&str]) -> bool {
    std::process::Command::new(program)
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(target_os = "linux")]
fn detect_nologin_shell() -> &'static str {
    for candidate in ["/usr/sbin/nologin", "/sbin/nologin", "/bin/false"] {
        if Path::new(candidate).exists() {
            return candidate;
        }
    }
    "/bin/false"
}

fn install_binary_atomic(src: &Path, dst: &Path) -> Result<()> {
    let parent = dst.parent().context("安装目标路径无效")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("创建安装目录失败: {}", parent.display()))?;
    let tmp = parent.join(format!(".{SERVICE_NAME}.new-{}", uuid::Uuid::new_v4()));
    fs::copy(src, &tmp).with_context(|| format!("复制程序文件失败: {}", dst.display()))?;
    set_unix_mode(&tmp, 0o755)?;
    fs::rename(&tmp, dst).with_context(|| {
        let _ = fs::remove_file(&tmp);
        format!("替换程序文件失败: {}", dst.display())
    })?;
    Ok(())
}

fn set_unix_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .with_context(|| format!("设置文件权限失败: {}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

#[cfg(test)]
mod polkit_plan_tests {
    use super::*;

    #[test]
    fn polkit_rules_path_mode_and_plan_lifecycle() {
        let sys_paths = LinuxPaths::system(Path::new("/var/lib/lp-agent"));
        assert_eq!(
            sys_paths.polkit_rules,
            PathBuf::from("/etc/polkit-1/rules.d/50-lp-agent-networkmanager.rules")
        );

        let root = Path::new("/tmp/lp-agent-polkit-plan-test");
        let paths = LinuxPaths::under_root(root, Path::new("/var/lib/lp-agent"));
        assert_eq!(
            paths.polkit_rules,
            root.join("etc/polkit-1/rules.d/50-lp-agent-networkmanager.rules")
        );

        let install = build_install_plan(
            &paths,
            Path::new("/tmp/lp-agent"),
            false,
            true,
            false,
            true,
            "/usr/sbin/nologin",
        );
        let polkit_spec = install
            .files
            .iter()
            .find(|f| f.path == paths.polkit_rules)
            .expect("install plan must include NetworkManager polkit rules");
        assert_eq!(polkit_spec.mode, 0o644);
        assert_eq!(polkit_spec.content, embedded_polkit_rules());

        let uninstall = build_uninstall_plan(&paths);
        assert!(uninstall.remove_files.contains(&paths.polkit_rules));
        assert!(
            !uninstall
                .remove_empty_dirs
                .iter()
                .any(|d| d.ends_with("rules.d"))
        );
    }
}
