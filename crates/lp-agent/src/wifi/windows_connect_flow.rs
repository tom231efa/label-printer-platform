//! Cross-platform, permit-gated Windows Wi-Fi Direct `scan` and `connect` multi-step
//! orchestration so every OS write step and polling slice enforces `permit.check()` (including
//! outer-cancellation via [`crate::wifi::permit::CancelOnDrop`]) and can be exhaustively
//! unit-tested on Linux.

use crate::{
    agent_info, agent_warn,
    wifi::{
        UplinkHint, WifiError, WifiLease, WifiResult,
        permit::WifiWritePermit,
        uplink::{SubnetConflictCheck, check_lease_conflict},
        windows_ip::{
            canonical_nic_key, enrich_uplink_hint_from_adapters,
            guard::{
                UplinkProtectionSnapshot, guard_windows_connect, guard_windows_scan,
                verify_post_dhcp_nic_not_protected,
            },
        },
    },
};
use lp_agent_proto::ScannedWifiAp;
use std::time::{Duration, Instant};

/// Short wait slice used inside blocking ACM / DHCP / scan waits so permit revocation or outer
/// future cancellation aborts a blocking worker promptly without issuing another OS write.
pub(crate) const PERMIT_POLL_SLICE: Duration = Duration::from_millis(50);
const MAX_ASSOC_BUDGET: Duration = Duration::from_secs(12);
const MAX_SCAN_WAIT: Duration = Duration::from_secs(10);

/// Result of one DHCP poll step during [`execute_guarded_windows_connect`].
#[derive(Debug, Clone)]
pub(crate) struct WindowsDhcpPollResult {
    pub lease: WifiLease,
    pub has_dns_servers: bool,
}

/// Injectable OS operations for the multi-step Windows `connect` flow.
pub(crate) trait WindowsConnectOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot>;
    /// Captures pre-isolation IP/DNS baseline and records `wifi_nic_restore.json` before any write.
    /// Returns `true` when per-interface DNS isolation APIs are available.
    fn capture_baseline_and_record(&self, canonical: &str, if_index: u32) -> WifiResult<bool>;
    fn apply_ip_isolation(&self, if_index: u32, permit: &dyn WifiWritePermit) -> WifiResult<()>;
    fn apply_dns_isolation(&self, canonical: &str, permit: &dyn WifiWritePermit) -> WifiResult<()>;
    fn wlan_connect(
        &self,
        canonical: &str,
        ssid: &str,
        desired_bssid: Option<[u8; 6]>,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()>;
    /// Waits up to `slice` for an ACM association event. Returns `Ok(Some(()))` on association
    /// completion, `Ok(None)` when `slice` elapsed without completion, or `Err` on auth/link failure.
    fn poll_acm_slice(&self, slice: Duration) -> WifiResult<Option<()>>;
    /// Maps an association-timeout condition using any previously observed ACM failure reason.
    fn acm_timeout_error(&self, ssid: &str) -> WifiError;
    fn disable_background_scan(
        &self,
        canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()>;
    fn poll_dhcp_lease(
        &self,
        canonical: &str,
        if_index: u32,
        friendly_name: &str,
        ssid: &str,
        bssid: Option<String>,
    ) -> WifiResult<Option<WindowsDhcpPollResult>>;
    fn delete_default_routes(
        &self,
        if_index: u32,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<usize>;
    fn reapply_dns_after_dhcp(
        &self,
        canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()>;
    fn sleep_slice(&self, slice: Duration);
}

/// Injectable OS operations for the Windows `scan` flow.
pub(crate) trait WindowsScanOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot>;
    fn issue_wlan_scan(&self, canonical: &str, permit: &dyn WifiWritePermit) -> WifiResult<()>;
    /// Waits up to `slice` for `ScanComplete` / `ScanFail`. Returns `Ok(Some(()))` when finished,
    /// `Ok(None)` to keep waiting, or `Err` on failure.
    fn poll_scan_slice(&self, slice: Duration) -> WifiResult<Option<()>>;
    fn read_scanned_aps(&self, canonical: &str) -> WifiResult<Vec<ScannedWifiAp>>;
}

/// Executes the permit-gated Windows `scan` flow, checking `permit.check()` before `WlanScan`,
/// across short wait slices, and before returning scanned APs.
pub(crate) fn execute_guarded_windows_scan(
    canonical_nic: &str,
    base_hint: &UplinkHint,
    timeout: Duration,
    permit: &dyn WifiWritePermit,
    ops: &dyn WindowsScanOps,
) -> WifiResult<Vec<ScannedWifiAp>> {
    permit.check()?;
    let canonical = canonical_nic_key(canonical_nic);
    let snap = ops.snapshot_uplink(base_hint);
    let _ = guard_windows_scan(&canonical, snap.as_ref().map_err(Clone::clone))?;

    permit.check()?;
    ops.issue_wlan_scan(&canonical, permit)?;

    let wait_limit = timeout.clamp(Duration::from_millis(50), MAX_SCAN_WAIT);
    let deadline = Instant::now() + wait_limit;
    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        permit.check()?;
        let slice = rem.min(PERMIT_POLL_SLICE);
        if ops.poll_scan_slice(slice)?.is_some() {
            break;
        }
    }

    permit.check()?;
    ops.read_scanned_aps(&canonical)
}

/// Executes the full permit-gated Windows `connect` flow.
///
/// Checks `permit.check()` immediately before EVERY OS NIC mutation (`SetIpInterfaceEntry`,
/// `SetInterfaceDnsSettings`, `WlanConnect`, `WlanSetInterface`, `DeleteIpForwardEntry2`, post-DHCP
/// DNS isolation) and at every 50 ms wait slice so permit revocation, generation change, TTL
/// expiry, or outer cancellation stops the worker thread before the next OS write.
///
/// Does NOT perform ad-hoc unpermitted rollback on failure; the caller's pool single-cleanup-owner
/// tears down and restores `wifi_nic_restore.json` under a `WifiCleanupPermit`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_guarded_windows_connect(
    canonical_nic: &str,
    ssid: &str,
    desired_bssid: Option<[u8; 6]>,
    desired_bssid_str: Option<String>,
    timeout: Duration,
    base_hint: &UplinkHint,
    permit: &dyn WifiWritePermit,
    ops: &dyn WindowsConnectOps,
) -> WifiResult<WifiLease> {
    permit.check()?;
    let canonical = canonical_nic_key(canonical_nic);
    let snap = ops.snapshot_uplink(base_hint)?;
    let target_adapter = guard_windows_connect(&canonical, Ok(&snap))?;

    let if_index = target_adapter.if_index;
    let friendly_name = target_adapter.friendly_name.clone();
    let effective_uplink_hint =
        enrich_uplink_hint_from_adapters(base_hint, &snap.protected_ifs, &snap.adapters);

    // 1. Capture pre-isolation IP & DNS baseline and persist restore snapshot BEFORE mutating any
    //    NIC setting. Missing DNS baseline or snapshot failure aborts the connection immediately.
    permit.check()?;
    let has_dns_api = ops.capture_baseline_and_record(&canonical, if_index)?;
    if !has_dns_api {
        return Err(WifiError::Io(
            "无法读取副网卡 DNS 隔离基线，已拒绝建立未隔离直连".into(),
        ));
    }

    // 2. Apply required IP & DNS isolation, failing the connection immediately if either fails.
    permit.check()?;
    ops.apply_ip_isolation(if_index, permit)?;

    permit.check()?;
    ops.apply_dns_isolation(&canonical, permit)?;

    // 3. Initiate temporary-profile WlanConnect after re-verifying permit.
    permit.check()?;
    let overall_budget = timeout.max(Duration::from_millis(100));
    let overall_deadline = Instant::now() + overall_budget;
    ops.wlan_connect(&canonical, ssid, desired_bssid, permit)?;

    // 4. Wait for ACM association in bounded slices checking permit on every slice.
    let assoc_budget = (overall_budget / 2)
        .clamp(Duration::from_millis(50), MAX_ASSOC_BUDGET)
        .min(overall_budget);
    let assoc_deadline = (Instant::now() + assoc_budget).min(overall_deadline);
    loop {
        permit.check()?;
        let Some(rem) = assoc_deadline.checked_duration_since(Instant::now()) else {
            return Err(ops.acm_timeout_error(ssid));
        };
        if rem.is_zero() {
            return Err(ops.acm_timeout_error(ssid));
        }
        let slice = rem.min(PERMIT_POLL_SLICE);
        if ops.poll_acm_slice(slice)?.is_some() {
            break;
        }
    }

    // 5. Re-verify BOTH live permit AND live uplink snapshot before disabling background scan.
    permit.check()?;
    let post_assoc_snap = ops.snapshot_uplink(base_hint)?;
    let _ = guard_windows_connect(&canonical, Ok(&post_assoc_snap))?;
    permit.check()?;
    if let Err(err) = ops.disable_background_scan(&canonical, permit) {
        permit.check()?;
        agent_warn!(
            "wifi",
            "禁用副网卡后台扫描失败（不影响直连） nic={} reason={err}",
            canonical
        );
    }

    // 6. Wait for DHCP lease and enforce post-DHCP route/DNS isolation with per-step permit checks.
    loop {
        permit.check()?;
        if let Some(dhcp) = ops.poll_dhcp_lease(
            &canonical,
            if_index,
            &friendly_name,
            ssid,
            desired_bssid_str.clone(),
        )? {
            permit.check()?;
            verify_post_dhcp_nic_not_protected(&canonical, if_index, &effective_uplink_hint)?;
            let fresh_snap = ops.snapshot_uplink(base_hint)?;
            let _ = guard_windows_connect(&canonical, Ok(&fresh_snap))?;
            let fresh_enriched_hint = enrich_uplink_hint_from_adapters(
                base_hint,
                &fresh_snap.protected_ifs,
                &fresh_snap.adapters,
            );
            verify_post_dhcp_nic_not_protected(&canonical, if_index, &fresh_enriched_hint)?;

            permit.check()?;
            let deleted = ops.delete_default_routes(if_index, permit)?;
            if deleted > 0 {
                agent_info!(
                    "wifi",
                    "已清理副网卡 DHCP 默认路由 nic={canonical} count={deleted}"
                );
            }
            if fresh_snap.has_any_v6_default_route_for(&canonical, Some(if_index)) {
                return Err(WifiError::Io(
                    "副网卡获取到 IPv6 默认路由，隔离未生效，已中止连接".into(),
                ));
            }

            if dhcp.has_dns_servers {
                permit.check()?;
                ops.reapply_dns_after_dhcp(&canonical, permit)?;
            }

            match check_lease_conflict(&dhcp.lease, &fresh_enriched_hint) {
                SubnetConflictCheck::Clear => {}
                SubnetConflictCheck::OverlappingSubnetWarning => {
                    agent_warn!(
                        "wifi",
                        "副网卡网段与主上行重叠，后续流量将按接口索引强绑定隔离 nic={} local_ip={}",
                        canonical,
                        dhcp.lease.local_ip
                    );
                }
                SubnetConflictCheck::ExactLocalIpConflict => {
                    return Err(WifiError::SubnetConflict(format!(
                        "副网卡分配地址 {} 与主上行完全冲突，已中止连接",
                        dhcp.lease.local_ip
                    )));
                }
            }

            permit.check()?;
            return Ok(dhcp.lease);
        }

        if Instant::now() >= overall_deadline {
            return Err(WifiError::DhcpFailed(format!(
                "已关联 {ssid} 但等待 IPv4 地址超时"
            )));
        }
        permit.check()?;
        let rem = overall_deadline.saturating_duration_since(Instant::now());
        ops.sleep_slice(rem.min(PERMIT_POLL_SLICE));
    }
}
