//! Read-only SCM config query (`--state-dir`) and Windows Wi-Fi Direct recovery logging helpers
//! split out of `windows_scm.rs`.

use crate::{agent_info, agent_warn, wifi::WifiCleanupStatus};
use std::{
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError},
    System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW,
        QueryServiceConfigW, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_QUERY_CONFIG,
    },
};

struct QueryScHandle(SC_HANDLE);

impl Drop for QueryScHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
}

/// Queries the installed Windows Service's `--state-dir` from `lpBinaryPathName` using
/// `SC_MANAGER_CONNECT` + `SERVICE_QUERY_CONFIG`.
pub fn query_service_state_dir(name: &str) -> Option<PathBuf> {
    query_service_state_dir_checked(name).ok()
}

/// Positively resolves the installed Windows Service's state directory from `lpBinaryPathName`,
/// failing closed when SCM or service config cannot be queried.
pub fn query_service_state_dir_checked(name: &str) -> anyhow::Result<PathBuf> {
    let scm = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        anyhow::bail!("无法确认服务目录，未停止服务");
    }
    let scm_guard = QueryScHandle(scm);
    let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let svc = unsafe { OpenServiceW(scm_guard.0, name_w.as_ptr(), SERVICE_QUERY_CONFIG) };
    if svc.is_null() {
        anyhow::bail!("无法确认服务目录，未停止服务");
    }
    let svc_guard = QueryScHandle(svc);
    let mut needed: u32 = 0;
    let first = unsafe { QueryServiceConfigW(svc_guard.0, null_mut(), 0, &mut needed) };
    if first != 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER || needed == 0 {
        anyhow::bail!("无法确认服务目录，未停止服务");
    }
    let mut buf = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    let buf_bytes = (buf.len() * std::mem::size_of::<usize>()) as u32;
    let ok = unsafe {
        QueryServiceConfigW(svc_guard.0, buf.as_mut_ptr().cast(), buf_bytes, &mut needed)
    };
    if ok == 0 {
        anyhow::bail!("无法确认服务目录，未停止服务");
    }
    let ptr = unsafe { (*(buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>())).lpBinaryPathName };
    if ptr.is_null() {
        anyhow::bail!("无法确认服务目录，未停止服务");
    }
    let mut len = 0usize;
    while len < 32_768 && unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    let cmdline = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) });
    if cmdline.trim().is_empty() {
        anyhow::bail!("无法确认服务目录，未停止服务");
    }
    Ok(
        crate::service::parse_state_dir_from_service_cmdline(&cmdline)
            .unwrap_or_else(crate::service::default_service_state_dir),
    )
}

pub(super) async fn recover_windows_wifi_state(state_dir: &Path, stage: &str) -> WifiCleanupStatus {
    use crate::wifi::windows::WindowsWifiDirectBackend;

    let backend = std::sync::Arc::new(WindowsWifiDirectBackend::new(state_dir.to_path_buf()));
    let status = crate::service::recover_wifi_leftover_status_via_pool(state_dir, backend).await;
    match &status {
        WifiCleanupStatus::Cleaned => {
            agent_info!("wifi", "Windows 无线直连{stage}完成");
        }
        WifiCleanupStatus::PendingCleanup { reason } => {
            agent_warn!(
                "wifi",
                "Windows 无线直连{stage}未完成，保留待清理 reason={reason}"
            );
        }
        WifiCleanupStatus::Failed { reason } => {
            agent_warn!("wifi", "Windows 无线直连{stage}失败 reason={reason}");
        }
    }
    status
}
