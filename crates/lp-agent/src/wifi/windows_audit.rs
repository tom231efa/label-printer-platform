//! Pure Windows route and DNS pollution audit verdict helpers comparing pre-connect baseline,
//! connected state, and post-disconnect state.

use super::{
    DefaultRouteEntry, Ipv4CidrSerde, WIFI_NIC_RESTORE_CORRUPT_INFIX, WIFI_NIC_RESTORE_FILE,
    WindowsDnsSnapshot, WindowsIpInterfaceSnapshot,
};
use crate::{agent_warn, state::unix_now};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    net::Ipv4Addr,
    path::{Path, PathBuf},
};

/// Snapshot of system routing and target secondary-NIC state captured before, during, and after a
/// diagnostic connect/disconnect cycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostNetAuditPoint {
    pub secondary_if_index: u32,
    pub secondary_ip_interface: Option<WindowsIpInterfaceSnapshot>,
    pub secondary_dns_settings: Option<WindowsDnsSnapshot>,
    pub secondary_dns_servers_v4: Vec<Ipv4Addr>,
    pub secondary_ipv4_addrs: Vec<Ipv4CidrSerde>,
    pub default_routes: Vec<DefaultRouteEntry>,
    pub primary_dns_servers_v4: Vec<Ipv4Addr>,
    pub restore_file_exists: bool,
}

/// Pure audit verdict comparing pre-connect baseline, connected state, and post-disconnect state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteDnsAuditVerdict {
    pub default_route_polluted: bool,
    pub dns_polluted: bool,
    pub restored_to_baseline: bool,
    pub findings: Vec<String>,
}

/// Evaluates whether connecting polluted default routes or DNS, and whether disconnecting restored
/// the adapter and host back to the pre-connect baseline.
pub fn evaluate_route_dns_audit(
    baseline: &HostNetAuditPoint,
    during: Option<&HostNetAuditPoint>,
    after: &HostNetAuditPoint,
) -> RouteDnsAuditVerdict {
    let mut findings = Vec::new();
    let mut default_route_polluted = false;
    let mut dns_polluted = false;

    let primary_default_ifs = lowest_metric_default_if_set(&baseline.default_routes);

    if let Some(during) = during {
        let sec_has_default = during
            .default_routes
            .iter()
            .any(|r| r.if_index == baseline.secondary_if_index);
        if sec_has_default {
            default_route_polluted = true;
            findings.push("连接期间副网卡出现了 0.0.0.0/0 默认路由".into());
        }
        let during_primary_ifs = lowest_metric_default_if_set(&during.default_routes);
        if !primary_default_ifs.is_empty() && during_primary_ifs != primary_default_ifs {
            default_route_polluted = true;
            findings.push(format!(
                "连接期间最低跃点默认路由网卡发生变化（基线 {:?} -> 当前 {:?}）",
                primary_default_ifs, during_primary_ifs
            ));
        }
        if !during.secondary_dns_servers_v4.is_empty() {
            dns_polluted = true;
            findings.push(format!(
                "连接期间副网卡暴露了 IPv4 DNS 服务器：{:?}",
                during.secondary_dns_servers_v4
            ));
        }
        if during.primary_dns_servers_v4 != baseline.primary_dns_servers_v4 {
            dns_polluted = true;
            findings.push("连接期间主上行网卡 DNS 服务器列表发生变化".into());
        }
    }

    let mut restored_to_baseline = true;
    if after.secondary_ip_interface != baseline.secondary_ip_interface {
        restored_to_baseline = false;
        findings.push(format!(
            "断开后副网卡 IP 接口属性未完全恢复（基线 {:?} -> 当前 {:?}）",
            baseline.secondary_ip_interface, after.secondary_ip_interface
        ));
    }
    if after.secondary_dns_settings != baseline.secondary_dns_settings {
        restored_to_baseline = false;
        findings.push("断开后副网卡 DNS 配置与基线不一致".into());
    }
    if after.restore_file_exists {
        restored_to_baseline = false;
        findings.push(format!("断开后恢复快照文件 {WIFI_NIC_RESTORE_FILE} 仍残留"));
    }
    let after_primary_ifs = lowest_metric_default_if_set(&after.default_routes);
    if !primary_default_ifs.is_empty() && after_primary_ifs != primary_default_ifs {
        restored_to_baseline = false;
        findings.push(format!(
            "断开后主默认路由网卡与基线不一致（基线 {:?} -> 当前 {:?}）",
            primary_default_ifs, after_primary_ifs
        ));
    }
    if after.primary_dns_servers_v4 != baseline.primary_dns_servers_v4 {
        restored_to_baseline = false;
        findings.push("断开后主上行网卡 DNS 服务器列表与基线不一致".into());
    }

    RouteDnsAuditVerdict {
        default_route_polluted,
        dns_polluted,
        restored_to_baseline,
        findings,
    }
}

pub(crate) fn lowest_metric_default_if_set(routes: &[DefaultRouteEntry]) -> BTreeSet<u32> {
    let Some(min_metric) = routes
        .iter()
        .filter(|r| r.if_index != 0)
        .map(DefaultRouteEntry::effective_metric)
        .min()
    else {
        return BTreeSet::new();
    };
    routes
        .iter()
        .filter(|r| r.if_index != 0 && r.effective_metric() == min_metric)
        .map(|r| r.if_index)
        .collect()
}

/// Quarantines a corrupt `wifi_nic_restore.json` in place by renaming it with a Unix timestamp
/// suffix while preserving (never relaxing) permissions, then logs a warning.
pub(super) fn quarantine_corrupt_restore_file(
    path: &Path,
    orig_meta: &fs::Metadata,
    reason: &str,
) -> Result<PathBuf> {
    let parent = path.parent().context("无线网卡恢复快照路径无效")?;
    let ts = unix_now().max(0);
    let mut target = None;
    for seq in 0u32..1000 {
        let name = if seq == 0 {
            format!("{WIFI_NIC_RESTORE_FILE}{WIFI_NIC_RESTORE_CORRUPT_INFIX}{ts}")
        } else {
            format!("{WIFI_NIC_RESTORE_FILE}{WIFI_NIC_RESTORE_CORRUPT_INFIX}{ts}-{seq}")
        };
        let candidate = parent.join(name);
        if fs::symlink_metadata(&candidate).is_err() {
            target = Some(candidate);
            break;
        }
    }
    let Some(quarantined) = target else {
        bail!("无法生成唯一的损坏恢复快照隔离文件名");
    };
    fs::rename(path, &quarantined)
        .with_context(|| format!("隔离损坏的无线网卡恢复快照失败: {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let orig_mode = orig_meta.permissions().mode() & 0o777;
        if (orig_mode & 0o077) != 0 {
            let tighter = orig_mode & 0o600;
            let _ = fs::set_permissions(&quarantined, fs::Permissions::from_mode(tighter));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = orig_meta;
    }
    agent_warn!(
        "wifi",
        "无线网卡恢复快照已损坏，已隔离为 {} 并按无残留记录继续 reason={reason}",
        quarantined.display()
    );
    Ok(quarantined)
}
