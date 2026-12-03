//! Report data models, human-readable formatters, and live Windows host inspector for
//! `lp-agent wifi-diag`.

#[cfg(windows)]
use super::DiagHostInspector;
#[cfg(windows)]
use crate::wifi::{UplinkHint, windows_ip::WindowsNicRestoreStore};
use crate::wifi::{
    WifiInterfaceInfo,
    windows_ip::{
        DefaultRouteEntry, HostNetAuditPoint, LocationConsentState, RouteDnsAuditVerdict,
        WindowsDnsSnapshot, WindowsIpInterfaceSnapshot,
    },
};
use lp_agent_proto::{ScannedWifiAp, WifiDirectHostStatus, WifiSecurityKind};
use serde::Serialize;
use std::net::Ipv4Addr;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct DiagInterfaceRow {
    pub nic_id: String,
    pub display_name: String,
    pub if_index: Option<u32>,
    pub mac_address: Option<String>,
    pub is_physical_wifi: bool,
    pub powered: bool,
    pub link_state: String,
    pub is_primary_uplink: bool,
    pub role: String,
    pub current_ssid: Option<String>,
    pub ipv4_addrs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_interface: Option<WindowsIpInterfaceSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_settings: Option<WindowsDnsSnapshot>,
    pub dns_servers_v4: Vec<Ipv4Addr>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum LiveLocationProbe {
    Allowed {
        nic_id: String,
        cached_networks: usize,
    },
    Denied {
        nic_id: String,
        detail: String,
    },
    Error {
        nic_id: String,
        detail: String,
    },
    Skipped {
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct WifiDiagStatusReport {
    pub platform: &'static str,
    pub supported: bool,
    pub state_dir: String,
    pub host_status: WifiDirectHostStatus,
    pub eligible_nic_ids: Vec<String>,
    pub machine_location_consent: LocationConsentState,
    pub live_location_probe: LiveLocationProbe,
    pub restore_file_exists: bool,
    pub pending_restore_nics: Vec<String>,
    pub superseded_restore_nics: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restore_file_error: Option<String>,
    pub corrupt_restore_files: Vec<String>,
    pub default_routes: Vec<DefaultRouteEntry>,
    pub primary_dns_servers_v4: Vec<Ipv4Addr>,
    pub interfaces: Vec<DiagInterfaceRow>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct WifiDiagScanReport {
    pub nic_id: String,
    pub display_name: String,
    pub ap_count: usize,
    pub aps: Vec<ScannedWifiAp>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct DiagLeaseSummary {
    pub nic_id: String,
    pub if_index: Option<u32>,
    pub ssid: String,
    pub bssid: Option<String>,
    pub local_ip: Ipv4Addr,
    pub prefix_len: u8,
    pub dhcp_server_ip: Option<Ipv4Addr>,
    pub gateway_ip: Option<Ipv4Addr>,
    pub candidate_printer_ips: Vec<Ipv4Addr>,
    pub subnet_conflict: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct WifiDiagTestConnectReport {
    pub nic_id: String,
    pub display_name: String,
    pub target_ssid: String,
    pub security: WifiSecurityKind,
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease: Option<DiagLeaseSummary>,
    pub status_during: Option<String>,
    pub disconnect_ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disconnect_error: Option<String>,
    pub status_after: Option<String>,
    pub baseline: HostNetAuditPoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub during: Option<HostNetAuditPoint>,
    pub after: HostNetAuditPoint,
    pub audit: RouteDnsAuditVerdict,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct WifiDiagRecoverReport {
    pub state_dir: String,
    pub had_pending_entries: Vec<String>,
    pub remaining_entries: Vec<String>,
    pub superseded_restore_nics: Vec<String>,
    pub restore_file_exists_after: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restore_file_error: Option<String>,
    pub corrupt_restore_files: Vec<String>,
    pub status: &'static str,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub(crate) fn basic_interface_row(iface: &WifiInterfaceInfo) -> DiagInterfaceRow {
    DiagInterfaceRow {
        nic_id: iface.nic_id.clone(),
        display_name: iface.display_name.clone(),
        if_index: iface.if_index,
        mac_address: iface.mac_address.clone(),
        is_physical_wifi: iface.is_physical_wifi,
        powered: iface.powered,
        link_state: format!("{:?}", iface.link_state),
        is_primary_uplink: iface.is_primary_uplink,
        role: format!("{:?}", iface.role),
        current_ssid: iface.current_ssid.clone(),
        ipv4_addrs: iface
            .ipv4_addrs
            .iter()
            .map(|c| format!("{}/{}", c.addr, c.prefix_len))
            .collect(),
        ip_interface: None,
        dns_settings: None,
        dns_servers_v4: Vec::new(),
    }
}

pub(crate) fn format_status_report(r: &WifiDiagStatusReport) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "无线直连状态：host_status={:?} supported={} platform={}",
        r.host_status, r.supported, r.platform
    ));
    lines.push(format!("状态目录：{}", r.state_dir));
    lines.push(format!(
        "位置权限（系统注册表）：{:?}",
        r.machine_location_consent
    ));
    lines.push(format!("位置权限（接口实测）：{:?}", r.live_location_probe));
    lines.push(format!(
        "恢复快照文件：exists={} pending={:?} superseded_pending_interface_restore={:?}",
        r.restore_file_exists, r.pending_restore_nics, r.superseded_restore_nics
    ));
    if let Some(err) = &r.restore_file_error {
        lines.push(format!("恢复快照解析失败：{err}"));
    }
    if !r.corrupt_restore_files.is_empty() {
        lines.push(format!(
            "已隔离损坏恢复快照备份：{:?}",
            r.corrupt_restore_files
        ));
    }
    lines.push(format!("主上行 DNS：{:?}", r.primary_dns_servers_v4));
    lines.push(format!("系统默认路由（{} 条）：", r.default_routes.len()));
    for route in &r.default_routes {
        lines.push(format!(
            "  - if={} next_hop={} route_metric={} if_metric={} effective={}",
            route.if_index,
            route.next_hop,
            route.route_metric,
            route.interface_metric,
            route.effective_metric()
        ));
    }
    lines.push(format!("无线网卡（{} 块）：", r.interfaces.len()));
    for nic in &r.interfaces {
        lines.push(format!(
            "  - {} | {} | role={} | state={} | uplink={} | powered={} | if={:?} | ipv4={:?} | dns={:?}",
            nic.nic_id,
            nic.display_name,
            nic.role,
            nic.link_state,
            nic.is_primary_uplink,
            nic.powered,
            nic.if_index,
            nic.ipv4_addrs,
            nic.dns_servers_v4
        ));
    }
    lines.join("\n")
}

pub(crate) fn format_scan_report(r: &WifiDiagScanReport) -> String {
    let mut lines = vec![format!(
        "扫描完成：nic={} ({}) 发现 {} 个网络",
        r.nic_id, r.display_name, r.ap_count
    )];
    for ap in &r.aps {
        lines.push(format!(
            "  - SSID={} | BSSID={} | 信号={:?}% | 安全={:?}",
            ap.ssid,
            ap.bssid.as_deref().unwrap_or("-"),
            ap.signal_percent,
            ap.security
        ));
    }
    lines.join("\n")
}

pub(crate) fn format_test_connect_report(r: &WifiDiagTestConnectReport) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "直连实测：nic={} ({}) ssid={} security={:?}",
        r.nic_id, r.display_name, r.target_ssid, r.security
    ));
    if r.connected {
        if let Some(lease) = &r.lease {
            lines.push(format!(
                "连接结果：成功 ip={}/{} dhcp={:?} gw={:?} candidate_ips={:?} conflict={}",
                lease.local_ip,
                lease.prefix_len,
                lease.dhcp_server_ip,
                lease.gateway_ip,
                lease.candidate_printer_ips,
                lease.subnet_conflict
            ));
        }
    } else {
        lines.push(format!(
            "连接结果：失败 error={}",
            r.connect_error.as_deref().unwrap_or("未知错误")
        ));
    }
    lines.push(format!(
        "断开恢复：ok={} error={:?} status_after={:?}",
        r.disconnect_ok, r.disconnect_error, r.status_after
    ));
    lines.push(format!(
        "隔离审计：default_route_polluted={} dns_polluted={} restored_to_baseline={}",
        r.audit.default_route_polluted, r.audit.dns_polluted, r.audit.restored_to_baseline
    ));
    if r.audit.findings.is_empty() {
        lines.push("审计详情：未发现路由/DNS 污染或恢复残留".into());
    } else {
        lines.push("审计发现：".into());
        for finding in &r.audit.findings {
            lines.push(format!("  - {finding}"));
        }
    }
    lines.join("\n")
}

pub(crate) fn format_recover_report(r: &WifiDiagRecoverReport) -> String {
    let mut lines = vec![format!(
        "残留恢复：ok={} status={} state_dir={} had_pending={:?} remaining={:?} superseded_pending_interface_restore={:?} file_exists_after={} error={:?}",
        r.ok,
        r.status,
        r.state_dir,
        r.had_pending_entries,
        r.remaining_entries,
        r.superseded_restore_nics,
        r.restore_file_exists_after,
        r.error
    )];
    if let Some(err) = &r.restore_file_error {
        lines.push(format!("恢复快照解析失败：{err}"));
    }
    if !r.corrupt_restore_files.is_empty() {
        lines.push(format!(
            "已隔离损坏恢复快照备份：{:?}",
            r.corrupt_restore_files
        ));
    }
    lines.join("\n")
}

#[cfg(windows)]
pub(crate) struct WindowsLiveDiagInspector {
    pub(crate) backend: crate::wifi::windows::WindowsWifiDirectBackend,
}

#[cfg(windows)]
impl DiagHostInspector for WindowsLiveDiagInspector {
    fn machine_location_consent(&self) -> LocationConsentState {
        crate::wifi::windows_ip_native::read_machine_location_consent()
    }

    fn probe_location_on_nic(&self, nic_id: &str) -> LiveLocationProbe {
        match self.backend.probe_location_permission_on_nic(nic_id) {
            Ok(cached_networks) => LiveLocationProbe::Allowed {
                nic_id: nic_id.to_owned(),
                cached_networks,
            },
            Err(crate::wifi::WifiError::LocationPermissionDenied(detail)) => {
                LiveLocationProbe::Denied {
                    nic_id: nic_id.to_owned(),
                    detail,
                }
            }
            Err(err) => LiveLocationProbe::Error {
                nic_id: nic_id.to_owned(),
                detail: err.to_string(),
            },
        }
    }

    fn capture_audit_point(
        &self,
        nic_id: &str,
        if_index: u32,
        restore_store: &WindowsNicRestoreStore,
    ) -> HostNetAuditPoint {
        use crate::wifi::{
            uplink::derive_uplink_hint_from_state_dir,
            windows_ip::compute_protected_if_indices,
            windows_ip_native::{
                get_dns_settings_snapshot, get_ip_interface_snapshot, query_adapter_ip_snapshots,
                query_default_routes_v4,
            },
            windows_profile::parse_guid,
        };

        let adapters = query_adapter_ip_snapshots().unwrap_or_default();
        let default_routes = query_default_routes_v4(&adapters).unwrap_or_default();
        let base_hint = derive_uplink_hint_from_state_dir(&self.backend.state_dir());
        let protected = compute_protected_if_indices(&base_hint, None, &default_routes, &adapters);
        let secondary_adapter = adapters.iter().find(|a| {
            a.nic_id.eq_ignore_ascii_case(nic_id) || (if_index != 0 && a.if_index == if_index)
        });
        let eff_if = secondary_adapter.map(|a| a.if_index).unwrap_or(if_index);
        let secondary_ip_interface = (eff_if != 0)
            .then(|| get_ip_interface_snapshot(eff_if).ok())
            .flatten();
        let secondary_dns_settings =
            parse_guid(nic_id).and_then(|g| get_dns_settings_snapshot(g).ok());
        let secondary_dns_servers_v4 = secondary_adapter
            .map(|a| a.dns_servers_v4.clone())
            .unwrap_or_default();
        let secondary_ipv4_addrs = secondary_adapter
            .map(|a| a.ipv4_addrs.clone())
            .unwrap_or_default();

        let mut primary_dns_servers_v4 = Vec::new();
        for adapter in &adapters {
            if protected.contains(&adapter.if_index) {
                for dns in &adapter.dns_servers_v4 {
                    if !primary_dns_servers_v4.contains(dns) {
                        primary_dns_servers_v4.push(*dns);
                    }
                }
            }
        }

        HostNetAuditPoint {
            secondary_if_index: eff_if,
            secondary_ip_interface,
            secondary_dns_settings,
            secondary_dns_servers_v4,
            secondary_ipv4_addrs,
            default_routes,
            primary_dns_servers_v4,
            restore_file_exists: restore_store.exists(),
        }
    }

    fn enrich_interface_row(&self, iface: &WifiInterfaceInfo) -> DiagInterfaceRow {
        use crate::wifi::{
            windows_ip_native::{
                get_dns_settings_snapshot, get_ip_interface_snapshot, query_adapter_ip_snapshots,
            },
            windows_profile::parse_guid,
        };

        let mut row = basic_interface_row(iface);
        if let Some(if_idx) = iface.if_index {
            row.ip_interface = get_ip_interface_snapshot(if_idx).ok();
        }
        if let Some(guid) = parse_guid(&iface.nic_id) {
            row.dns_settings = get_dns_settings_snapshot(guid).ok();
        }
        if let Ok(adapters) = query_adapter_ip_snapshots()
            && let Some(a) = adapters
                .iter()
                .find(|a| a.nic_id.eq_ignore_ascii_case(&iface.nic_id))
        {
            row.dns_servers_v4 = a.dns_servers_v4.clone();
        }
        row
    }

    fn system_routes_and_primary_dns(&self) -> (Vec<DefaultRouteEntry>, Vec<Ipv4Addr>, UplinkHint) {
        use crate::wifi::{
            uplink::derive_uplink_hint_from_state_dir,
            windows_ip::compute_protected_if_indices,
            windows_ip_native::{query_adapter_ip_snapshots, query_default_routes_v4},
        };

        let adapters = query_adapter_ip_snapshots().unwrap_or_default();
        let default_routes = query_default_routes_v4(&adapters).unwrap_or_default();
        let base_hint = derive_uplink_hint_from_state_dir(&self.backend.state_dir());
        let protected = compute_protected_if_indices(&base_hint, None, &default_routes, &adapters);
        let mut primary_dns = Vec::new();
        for adapter in &adapters {
            if protected.contains(&adapter.if_index) {
                for dns in &adapter.dns_servers_v4 {
                    if !primary_dns.contains(dns) {
                        primary_dns.push(*dns);
                    }
                }
            }
        }
        (default_routes, primary_dns, base_hint)
    }

    fn post_disconnect_settle_delay(&self) -> std::time::Duration {
        std::time::Duration::from_millis(500)
    }
}
