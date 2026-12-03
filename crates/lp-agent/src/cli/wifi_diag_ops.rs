//! Execution handlers for `lp-agent wifi-diag` subcommands, routing all NIC write operations
//! (`scan`, `test-connect`, `recover`) through [`WifiConnectionPool`] so diagnostic commands share
//! the exact same permit gate and single cleanup owner as the runtime service.

use super::{
    WifiDiagCommand, read_passphrase_file,
    report::{
        DiagInterfaceRow, DiagLeaseSummary, LiveLocationProbe, WifiDiagRecoverReport,
        WifiDiagScanReport, WifiDiagStatusReport, WifiDiagTestConnectReport, format_recover_report,
        format_scan_report, format_status_report, format_test_connect_report,
    },
    wifi_diag_help_text,
};
use crate::wifi::{
    UplinkHint, WifiDirectBackend, WifiInterfaceInfo, WifiNicRole,
    pool::{WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
    secrets::WifiSecretStore,
    uplink::{
        SubnetConflictCheck, WifiDirectConfig, WifiHostAssessment, assess_interfaces,
        check_lease_conflict,
    },
    windows_ip::{
        DefaultRouteEntry, HostNetAuditPoint, LocationConsentState, WindowsNicRestoreStore,
        evaluate_route_dns_audit,
    },
    windows_profile::normalize_guid_str,
};
use anyhow::{Result, bail};
use lp_agent_proto::WifiSecurityKind;
use std::{collections::HashSet, net::Ipv4Addr, path::Path, sync::Arc, time::Duration};

/// Platform-neutral host snapshot hooks enabling deterministic unit testing of `wifi-diag` logic
/// on Linux while using live `iphlpapi.dll` / Registry probes on Windows.
pub(crate) trait DiagHostInspector {
    fn machine_location_consent(&self) -> LocationConsentState;
    fn probe_location_on_nic(&self, nic_id: &str) -> LiveLocationProbe;
    fn capture_audit_point(
        &self,
        nic_id: &str,
        if_index: u32,
        restore_store: &WindowsNicRestoreStore,
    ) -> HostNetAuditPoint;
    fn enrich_interface_row(&self, iface: &WifiInterfaceInfo) -> DiagInterfaceRow;
    fn system_routes_and_primary_dns(&self) -> (Vec<DefaultRouteEntry>, Vec<Ipv4Addr>, UplinkHint);
    fn post_disconnect_settle_delay(&self) -> Duration;
}

pub(crate) async fn run_wifi_diag_with<H>(
    cmd: WifiDiagCommand,
    backend: Arc<dyn WifiDirectBackend>,
    inspector: &H,
) -> Result<String>
where
    H: DiagHostInspector + ?Sized,
{
    match cmd {
        WifiDiagCommand::Help => Ok(wifi_diag_help_text().to_owned()),
        WifiDiagCommand::Status { state_dir, json } => {
            run_status(&state_dir, json, backend.as_ref(), inspector).await
        }
        WifiDiagCommand::Scan {
            nic,
            state_dir,
            timeout_ms,
            json,
        } => run_scan(&nic, &state_dir, timeout_ms, json, backend, inspector).await,
        WifiDiagCommand::TestConnect {
            nic,
            ssid,
            bssid,
            security,
            password_file,
            timeout_secs,
            state_dir,
            json,
        } => {
            run_test_connect(
                &nic,
                &ssid,
                bssid.as_deref(),
                security,
                password_file.as_deref(),
                timeout_secs,
                &state_dir,
                json,
                backend,
                inspector,
            )
            .await
        }
        WifiDiagCommand::Recover { state_dir, json } => {
            run_recover(&state_dir, json, backend, inspector).await
        }
    }
}

async fn run_status<B, H>(
    state_dir: &Path,
    json: bool,
    backend: &B,
    inspector: &H,
) -> Result<String>
where
    B: WifiDirectBackend + ?Sized,
    H: DiagHostInspector + ?Sized,
{
    let cfg = WifiDirectConfig::load_effective(state_dir).unwrap_or_default();
    let (default_routes, primary_dns, uplink_hint) = inspector.system_routes_and_primary_dns();
    let snapshot = backend
        .inspect_host(uplink_hint.clone())
        .await
        .map_err(|err| anyhow::anyhow!("{err}"))?;
    let managed = HashSet::new();
    let initial = assess_interfaces(
        backend.is_supported(),
        snapshot.primary_uplink,
        snapshot.interfaces,
        &uplink_hint,
        &cfg.uplink_policy,
        &managed,
        false,
    );

    let probe_target = if initial.primary_uplink == crate::wifi::PrimaryUplinkKind::Wired {
        initial
            .interfaces
            .iter()
            .find(|i| i.role == WifiNicRole::Eligible)
            .or_else(|| {
                initial.interfaces.iter().find(|i| {
                    i.is_physical_wifi && i.powered && i.role != WifiNicRole::UplinkProtected
                })
            })
    } else {
        None
    };
    let live_probe = match probe_target {
        Some(iface) => inspector.probe_location_on_nic(&iface.nic_id),
        None => LiveLocationProbe::Skipped {
            reason: "当前联网方式或网卡状态不满足无线直连条件，已跳过位置权限实测".into(),
        },
    };
    let scan_denied = matches!(live_probe, LiveLocationProbe::Denied { .. });
    let assessment = assess_interfaces(
        backend.is_supported(),
        snapshot.primary_uplink,
        initial.interfaces,
        &uplink_hint,
        &cfg.uplink_policy,
        &managed,
        scan_denied,
    );

    let store = WindowsNicRestoreStore::new(state_dir);
    let restore_inspection = store.inspect_readonly();
    let pending_restore_nics = restore_inspection
        .pending_entries
        .into_iter()
        .map(|e| e.nic_id)
        .collect();
    let rows = assessment
        .interfaces
        .iter()
        .map(|iface| inspector.enrich_interface_row(iface))
        .collect();

    let report = WifiDiagStatusReport {
        platform: std::env::consts::OS,
        supported: backend.is_supported(),
        state_dir: state_dir.display().to_string(),
        host_status: assessment.host_status,
        eligible_nic_ids: assessment.eligible_nic_ids,
        machine_location_consent: inspector.machine_location_consent(),
        live_location_probe: live_probe,
        restore_file_exists: restore_inspection.restore_file_exists,
        pending_restore_nics,
        superseded_restore_nics: restore_inspection.superseded_nic_ids,
        restore_file_error: restore_inspection.live_file_corrupt_error,
        corrupt_restore_files: restore_inspection.corrupt_backup_files,
        default_routes,
        primary_dns_servers_v4: primary_dns,
        interfaces: rows,
    };

    if json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }
    Ok(format_status_report(&report))
}

fn build_diag_pool(
    state_dir: &Path,
    uplink_hint: UplinkHint,
    backend: Arc<dyn WifiDirectBackend>,
) -> WifiConnectionPool {
    let cfg = WifiDirectConfig::load_effective(state_dir).unwrap_or_default();
    WifiConnectionPool::new(
        backend,
        Arc::new(WifiSecretStore::in_memory()),
        cfg,
        uplink_hint,
    )
}

async fn run_scan<H>(
    nic_query: &str,
    state_dir: &Path,
    timeout_ms: u64,
    json: bool,
    backend: Arc<dyn WifiDirectBackend>,
    inspector: &H,
) -> Result<String>
where
    H: DiagHostInspector + ?Sized,
{
    let (_, _, uplink_hint) = inspector.system_routes_and_primary_dns();
    let target =
        resolve_and_guard_target_nic(nic_query, state_dir, &uplink_hint, backend.as_ref()).await?;
    let pool = build_diag_pool(state_dir, uplink_hint, backend);
    let outcome = pool
        .scan_on_nic(&target.nic_id, Some(Duration::from_millis(timeout_ms)))
        .await
        .map_err(|err| anyhow::anyhow!("{err}"))?;
    let report = WifiDiagScanReport {
        nic_id: target.nic_id,
        display_name: target.display_name,
        ap_count: outcome.aps.len(),
        aps: outcome.aps,
    };
    if json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }
    Ok(format_scan_report(&report))
}

#[allow(clippy::too_many_arguments)]
async fn run_test_connect<H>(
    nic_query: &str,
    ssid: &str,
    bssid: Option<&str>,
    security: WifiSecurityKind,
    password_file: Option<&Path>,
    timeout_secs: u64,
    state_dir: &Path,
    json: bool,
    backend: Arc<dyn WifiDirectBackend>,
    inspector: &H,
) -> Result<String>
where
    H: DiagHostInspector + ?Sized,
{
    let passphrase = match password_file {
        Some(path) => Some(read_passphrase_file(path)?),
        None => None,
    };
    let (_, _, uplink_hint) = inspector.system_routes_and_primary_dns();
    let target =
        resolve_and_guard_target_nic(nic_query, state_dir, &uplink_hint, backend.as_ref()).await?;
    let target_if_index = target.if_index.unwrap_or(0);
    let store = WindowsNicRestoreStore::new(state_dir);

    let baseline = inspector.capture_audit_point(&target.nic_id, target_if_index, &store);
    let pool = build_diag_pool(state_dir, uplink_hint.clone(), Arc::clone(&backend));
    let diag_key = format!("diag:{}", target.nic_id);
    let connect_result = pool
        .acquire_on_nic(
            &target.nic_id,
            WifiAcquireRequest {
                device_key: &diag_key,
                ssid,
                bssid,
                security,
                catalog_rule: None,
                explicit_passphrase: passphrase.as_ref(),
                purpose: WifiAcquirePurpose::InteractiveOp,
                connect_timeout: Some(Duration::from_secs(timeout_secs)),
            },
        )
        .await;
    drop(passphrase);

    let (
        connected,
        connect_error,
        lease_summary,
        during,
        status_during,
        disconnect_ok,
        disconnect_error,
    ) = match connect_result {
        Ok(mut guard) => {
            let lease = guard.lease().clone();
            let eff_if = lease.if_index.unwrap_or(target_if_index);
            let during_pt = inspector.capture_audit_point(&target.nic_id, eff_if, &store);
            let st = backend
                .query_status(&target.nic_id)
                .await
                .ok()
                .map(|s| format!("{:?}", s.state));
            let conflict = match check_lease_conflict(&lease, &uplink_hint) {
                SubnetConflictCheck::Clear => "clear",
                SubnetConflictCheck::OverlappingSubnetWarning => "overlapping_subnet_warning",
                SubnetConflictCheck::ExactLocalIpConflict => "exact_local_ip_conflict",
            };
            let summary = DiagLeaseSummary {
                nic_id: lease.nic_id.clone(),
                if_index: lease.if_index,
                ssid: lease.ssid.clone(),
                bssid: lease.bssid.clone(),
                local_ip: lease.local_ip,
                prefix_len: lease.prefix_len,
                dhcp_server_ip: lease.dhcp_server_ip,
                gateway_ip: lease.gateway_ip,
                candidate_printer_ips: lease.candidate_printer_ips(None),
                subnet_conflict: conflict,
            };
            guard.mark_link_broken();
            let (disc_ok, disc_err) = match guard.finish_checked().await {
                Ok(()) => (true, None),
                Err(err) => (false, Some(err.to_string())),
            };
            (
                true,
                None,
                Some(summary),
                Some(during_pt),
                st,
                disc_ok,
                disc_err,
            )
        }
        Err(err) => {
            let status = pool.disconnect_all_and_restore_status().await;
            let (disc_ok, disc_err) = (status.is_cleaned(), status.reason().map(str::to_owned));
            (
                false,
                Some(err.to_string()),
                None,
                None,
                None,
                disc_ok,
                disc_err,
            )
        }
    };

    let settle = inspector.post_disconnect_settle_delay();
    if !settle.is_zero() {
        tokio::time::sleep(settle).await;
    }

    let after = inspector.capture_audit_point(&target.nic_id, target_if_index, &store);
    let status_after = backend
        .query_status(&target.nic_id)
        .await
        .ok()
        .map(|s| format!("{:?}", s.state));
    let audit = evaluate_route_dns_audit(&baseline, during.as_ref(), &after);

    let report = WifiDiagTestConnectReport {
        nic_id: target.nic_id,
        display_name: target.display_name,
        target_ssid: ssid.to_owned(),
        security,
        connected,
        connect_error,
        lease: lease_summary,
        status_during,
        disconnect_ok,
        disconnect_error,
        status_after,
        baseline,
        during,
        after,
        audit,
    };

    if json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }
    Ok(format_test_connect_report(&report))
}

async fn run_recover<H>(
    state_dir: &Path,
    json: bool,
    backend: Arc<dyn WifiDirectBackend>,
    inspector: &H,
) -> Result<String>
where
    H: DiagHostInspector + ?Sized,
{
    let store = WindowsNicRestoreStore::new(state_dir);
    let before_inspection = store.inspect_readonly();
    let had_pending_entries: Vec<String> = before_inspection
        .pending_entries
        .into_iter()
        .map(|e| e.nic_id)
        .collect();
    let (_, _, uplink_hint) = inspector.system_routes_and_primary_dns();
    let pool = build_diag_pool(state_dir, uplink_hint, backend);
    let cleanup_status = pool.try_recover_leftover_state_status().await;
    let status = cleanup_status.status_tag();
    let ok = cleanup_status.is_cleaned();
    let error = cleanup_status.reason().map(str::to_owned);
    let after_inspection = store.inspect_readonly();
    let remaining_entries: Vec<String> = after_inspection
        .pending_entries
        .into_iter()
        .map(|e| e.nic_id)
        .collect();
    let report = WifiDiagRecoverReport {
        state_dir: state_dir.display().to_string(),
        had_pending_entries,
        remaining_entries,
        superseded_restore_nics: after_inspection.superseded_nic_ids,
        restore_file_exists_after: after_inspection.restore_file_exists,
        restore_file_error: after_inspection.live_file_corrupt_error,
        corrupt_restore_files: after_inspection.corrupt_backup_files,
        status,
        ok,
        error,
    };
    if json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }
    Ok(format_recover_report(&report))
}

async fn resolve_and_guard_target_nic<B: WifiDirectBackend + ?Sized>(
    nic_query: &str,
    state_dir: &Path,
    uplink_hint: &UplinkHint,
    backend: &B,
) -> Result<WifiInterfaceInfo> {
    let cfg = WifiDirectConfig::load_effective(state_dir).unwrap_or_default();
    let snapshot = backend
        .inspect_host(uplink_hint.clone())
        .await
        .map_err(|err| anyhow::anyhow!("{err}"))?;
    let managed = HashSet::new();
    let assessment: WifiHostAssessment = assess_interfaces(
        backend.is_supported(),
        snapshot.primary_uplink,
        snapshot.interfaces,
        uplink_hint,
        &cfg.uplink_policy,
        &managed,
        false,
    );
    let normalized_query = normalize_guid_str(nic_query);
    let trimmed = nic_query.trim();
    let matched = assessment.interfaces.into_iter().find(|iface| {
        iface.nic_id.eq_ignore_ascii_case(trimmed)
            || iface.display_name.eq_ignore_ascii_case(trimmed)
            || normalized_query
                .as_deref()
                .is_some_and(|g| iface.nic_id.eq_ignore_ascii_case(g))
    });
    let Some(target) = matched else {
        bail!("未找到无线网卡：{nic_query}（请先运行 lp-agent wifi-diag status 查看网卡 ID）");
    };
    match target.role {
        WifiNicRole::UplinkProtected => {
            bail!(
                "安全保护：禁止对主上行网卡 {} ({}) 执行无线直连操作",
                target.nic_id,
                target.display_name
            );
        }
        WifiNicRole::VirtualIgnored => {
            bail!(
                "拒绝操作虚拟网卡：{} ({})",
                target.nic_id,
                target.display_name
            );
        }
        WifiNicRole::PoweredOff => {
            bail!(
                "目标无线网卡射频已关闭或不可用：{} ({})",
                target.nic_id,
                target.display_name
            );
        }
        WifiNicRole::BusyUserWifi => {
            bail!(
                "安全保护：目标无线网卡 {} ({}) 当前已连接用户 Wi-Fi，诊断命令拒绝抢占",
                target.nic_id,
                target.display_name
            );
        }
        WifiNicRole::NotInAllowlist => {
            bail!(
                "目标无线网卡 {} ({}) 不在 wifi_direct_interfaces 白名单中",
                target.nic_id,
                target.display_name
            );
        }
        WifiNicRole::Eligible => Ok(target),
    }
}

#[cfg(windows)]
pub(super) async fn execute_wifi_diag_windows(cmd: WifiDiagCommand) -> Result<String> {
    use crate::state::default_state_dir;
    use crate::wifi::windows::WindowsWifiDirectBackend;

    let state_dir = match &cmd {
        WifiDiagCommand::Status { state_dir, .. }
        | WifiDiagCommand::Scan { state_dir, .. }
        | WifiDiagCommand::TestConnect { state_dir, .. }
        | WifiDiagCommand::Recover { state_dir, .. } => state_dir.clone(),
        WifiDiagCommand::Help => default_state_dir(),
    };
    let backend = WindowsWifiDirectBackend::new(state_dir);
    let inspector = super::report::WindowsLiveDiagInspector {
        backend: backend.clone(),
    };
    run_wifi_diag_with(cmd, Arc::new(backend), &inspector).await
}
