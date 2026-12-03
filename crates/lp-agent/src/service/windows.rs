//! Pure cross-platform Windows service installation & uninstallation plans.
//!
//! Windows runs `lp-agent` as a native Windows Service (SCM, `SERVICE_AUTO_START`, `LocalSystem`)
//! so it starts at boot without interactive login, accesses `GUID_DEVINTERFACE_USBPRINT` directly
//! like the Windows Print Spooler (`spoolsv.exe`), handles graceful `SERVICE_CONTROL_STOP`, and
//! has privileges for `DeleteService` and `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)` during
//! remote uninstall.

use crate::service::{
    SERVICE_DESCRIPTION, SERVICE_DISPLAY_NAME, SERVICE_NAME, paths_refer_to_same_file,
};
use std::path::{Path, PathBuf};

pub const WINDOWS_BINARY_NAME: &str = "lp-agent.exe";
pub const WINDOWS_RESTART_DELAY_MS: u32 = 5_000;
pub const WINDOWS_FAILURE_RESET_SECS: u32 = 86_400;

/// Well-known locale-independent Windows SIDs allowed on the private state directory & files.
pub const SID_LOCAL_SYSTEM: &str = "S-1-5-18";
pub const SID_BUILTIN_ADMINS: &str = "S-1-5-32-544";

/// All filesystem paths managed by Windows install/uninstall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsPaths {
    pub install_dir: PathBuf,
    pub binary_path: PathBuf,
    pub state_dir: PathBuf,
    pub temp_dir: PathBuf,
}

impl WindowsPaths {
    pub fn system(state_dir: &Path) -> Self {
        let program_files = default_program_files_dir();
        let install_dir = program_files.join(SERVICE_NAME);
        let temp_dir = default_system_temp_dir();
        Self {
            binary_path: install_dir.join(WINDOWS_BINARY_NAME),
            install_dir,
            state_dir: state_dir.to_path_buf(),
            temp_dir,
        }
    }

    /// Constructs Windows paths rooted under a test directory.
    pub fn under_root(root: &Path, state_dir: &Path) -> Self {
        let install_dir = root.join("Program Files").join(SERVICE_NAME);
        Self {
            binary_path: install_dir.join(WINDOWS_BINARY_NAME),
            install_dir,
            state_dir: state_dir.to_path_buf(),
            temp_dir: root.join("Windows").join("Temp"),
        }
    }
}

/// Native Windows Service configuration registered with the Service Control Manager (SCM).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsServiceSpec {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub binary_command_line: String,
    pub restart_delay_ms: u32,
    pub failure_reset_secs: u32,
}

/// Declarative exact full-replacement DACL policy enforced via Win32 `SetFileSecurityW`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsStateDirAclSpec {
    pub allowed_sids: Vec<String>,
    pub protected_dacl: bool,
    pub full_replacement: bool,
}

/// Complete declarative Windows install plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsInstallPlan {
    pub stop_existing_service: bool,
    pub copy_binary: Option<(PathBuf, PathBuf)>,
    pub state_dir: PathBuf,
    pub state_dir_acl: WindowsStateDirAclSpec,
    pub service: WindowsServiceSpec,
}

/// Complete declarative Windows uninstall plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsUninstallPlan {
    pub service_name: String,
    pub stop_service: bool,
    pub delete_service: bool,
    pub state_dir: PathBuf,
    pub binary_path: PathBuf,
    pub install_dir: PathBuf,
    pub deferred_delete_temp_dir: PathBuf,
}

/// Formats the SCM `lpBinaryPathName` value (`"<exe>" run --service --state-dir "<state_dir>"`).
pub fn format_service_command_line(binary_path: &Path, state_dir: &Path) -> String {
    format!(
        "\"{}\" run --service --state-dir \"{}\"",
        binary_path.display(),
        state_dir.display()
    )
}

/// Builds the declarative exact two-ACE protected DACL policy for `state_dir` and private files.
pub fn build_state_dir_acl_spec() -> WindowsStateDirAclSpec {
    WindowsStateDirAclSpec {
        allowed_sids: vec![SID_LOCAL_SYSTEM.to_owned(), SID_BUILTIN_ADMINS.to_owned()],
        protected_dacl: true,
        full_replacement: true,
    }
}

/// Builds a pure, deterministic Windows install plan.
pub fn build_install_plan(
    paths: &WindowsPaths,
    current_exe: &Path,
    already_installed: bool,
) -> WindowsInstallPlan {
    let copy_binary = if paths_refer_to_same_file(current_exe, &paths.binary_path) {
        None
    } else {
        Some((current_exe.to_path_buf(), paths.binary_path.clone()))
    };

    WindowsInstallPlan {
        stop_existing_service: already_installed,
        copy_binary,
        state_dir: paths.state_dir.clone(),
        state_dir_acl: build_state_dir_acl_spec(),
        service: WindowsServiceSpec {
            name: SERVICE_NAME.to_owned(),
            display_name: SERVICE_DISPLAY_NAME.to_owned(),
            description: SERVICE_DESCRIPTION.to_owned(),
            binary_command_line: format_service_command_line(&paths.binary_path, &paths.state_dir),
            restart_delay_ms: WINDOWS_RESTART_DELAY_MS,
            failure_reset_secs: WINDOWS_FAILURE_RESET_SECS,
        },
    }
}

/// Builds a pure, deterministic Windows uninstall plan.
pub fn build_uninstall_plan(paths: &WindowsPaths, from_service: bool) -> WindowsUninstallPlan {
    WindowsUninstallPlan {
        service_name: SERVICE_NAME.to_owned(),
        stop_service: !from_service,
        delete_service: true,
        state_dir: paths.state_dir.clone(),
        binary_path: paths.binary_path.clone(),
        install_dir: paths.install_dir.clone(),
        deferred_delete_temp_dir: paths.temp_dir.clone(),
    }
}

pub fn default_program_files_dir() -> PathBuf {
    std::env::var("ProgramFiles")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

pub fn default_program_data_dir() -> PathBuf {
    std::env::var("ProgramData")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

fn default_system_temp_dir() -> PathBuf {
    if let Ok(root) = std::env::var("SystemRoot")
        && !root.trim().is_empty()
    {
        return PathBuf::from(root).join("Temp");
    }
    std::env::temp_dir()
}
