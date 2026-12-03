//! Cross-platform primary-uplink fail-closed guards, remembered uplink hint cache, and
//! injectable disconnect/recovery orchestration for the Windows Wi-Fi Direct backend.
//!
//! Kept free of Win32 FFI calls so every fail-closed decision path can be unit-tested on Linux.

use crate::wifi::{
    PrimaryUplinkKind, UplinkHint, WifiError, WifiInterfaceInfo, WifiNicRole, WifiResult,
    windows_ip::{
        AdapterIpSnapshot, DefaultRouteEntry, DefaultRouteV6Entry, ISOLATED_INTERFACE_METRIC,
        WindowsPeerRouteProbe, audit::lowest_metric_default_if_set, canonical_nic_key,
        compute_protected_if_indices_with_v6, merge_wlan_and_ip_interface,
        uplink_kind::classify_windows_primary_uplink,
    },
};
use std::collections::HashSet;

pub use crate::wifi::{UplinkHintCache, is_uplink_hint_empty};

/// Authoritative snapshot of live Windows IP adapters, IPv4/IPv6 default routes, and protected
/// primary uplink interfaces computed from an [`UplinkHint`].
#[derive(Debug, Clone)]
pub struct UplinkProtectionSnapshot {
    pub hint: UplinkHint,
    pub adapters: Vec<AdapterIpSnapshot>,
    pub default_routes: Vec<DefaultRouteEntry>,
    pub default_routes_v6: Vec<DefaultRouteV6Entry>,
    pub best_platform_if: Option<u32>,
    pub peer_route_probes: Vec<WindowsPeerRouteProbe>,
    pub wlan_nic_ids: HashSet<String>,
    pub protected_ifs: HashSet<u32>,
    pub protected_ids: HashSet<String>,
}

impl UplinkProtectionSnapshot {
    /// Builds an [`UplinkProtectionSnapshot`] from live adapter/IPv4-route queries and `hint`.
    pub fn build(
        hint: UplinkHint,
        adapters: Vec<AdapterIpSnapshot>,
        default_routes: Vec<DefaultRouteEntry>,
        best_platform_if: Option<u32>,
    ) -> Self {
        Self::build_with_v6(hint, adapters, default_routes, Vec::new(), best_platform_if)
    }

    /// Builds an [`UplinkProtectionSnapshot`] from live adapter, IPv4 & IPv6 default-route
    /// queries, and `hint`.
    pub fn build_with_v6(
        hint: UplinkHint,
        adapters: Vec<AdapterIpSnapshot>,
        default_routes: Vec<DefaultRouteEntry>,
        default_routes_v6: Vec<DefaultRouteV6Entry>,
        best_platform_if: Option<u32>,
    ) -> Self {
        let protected_ifs = compute_protected_if_indices_with_v6(
            &hint,
            best_platform_if,
            &default_routes,
            &default_routes_v6,
            &adapters,
        );
        let mut protected_ids: HashSet<String> = adapters
            .iter()
            .filter(|a| {
                (a.if_index != 0 && protected_ifs.contains(&a.if_index))
                    || (a.ipv6_if_index != 0 && protected_ifs.contains(&a.ipv6_if_index))
            })
            .map(|a| canonical_nic_key(&a.nic_id))
            .collect();
        for id in &hint.protected_nic_ids {
            let key = canonical_nic_key(id);
            if !key.is_empty() {
                protected_ids.insert(key);
            }
        }
        Self {
            hint,
            adapters,
            default_routes,
            default_routes_v6,
            best_platform_if,
            peer_route_probes: Vec::new(),
            wlan_nic_ids: HashSet::new(),
            protected_ifs,
            protected_ids,
        }
    }

    /// Attaches enumerated Windows WLAN interface GUIDs so enumeration and pre-write guards share
    /// the exact same WLAN adapter evidence.
    pub fn with_wlan_nic_ids(mut self, ids: HashSet<String>) -> Self {
        self.wlan_nic_ids = ids
            .into_iter()
            .map(|id| canonical_nic_key(&id))
            .filter(|s| !s.is_empty())
            .collect();
        self
    }

    /// Attaches live `GetBestRoute2` peer route probes and propagates all resolved outbound
    /// interface indices into `protected_ifs` and `protected_ids`.
    pub fn with_peer_route_probes(mut self, probes: Vec<WindowsPeerRouteProbe>) -> Self {
        for probe in &probes {
            if let WindowsPeerRouteProbe::Interface(idx) = probe
                && *idx != 0
            {
                self.protected_ifs.insert(*idx);
            }
        }
        for adapter in &self.adapters {
            let v4 = adapter.if_index != 0 && self.protected_ifs.contains(&adapter.if_index);
            let v6 =
                adapter.ipv6_if_index != 0 && self.protected_ifs.contains(&adapter.ipv6_if_index);
            if v4 || v6 {
                if adapter.if_index != 0 {
                    self.protected_ifs.insert(adapter.if_index);
                }
                if adapter.ipv6_if_index != 0 {
                    self.protected_ifs.insert(adapter.ipv6_if_index);
                }
                self.protected_ids
                    .insert(canonical_nic_key(&adapter.nic_id));
            }
        }
        self.peer_route_probes = probes;
        self
    }

    /// Returns `true` when at least one primary-uplink interface was authoritatively identified
    /// (from [`UplinkHint`], `GetBestInterfaceEx`, IPv4 `0.0.0.0/0`, or IPv6 `::/0` default routes).
    ///
    /// When `false`, primary-uplink identity is unknown and all active NIC mutations must fail
    /// closed.
    pub fn has_primary_uplink_protection(&self) -> bool {
        !self.protected_ifs.is_empty() || !self.protected_ids.is_empty()
    }

    /// Merges a Windows WLAN adapter with this protection snapshot, failing closed to
    /// [`WifiNicRole::UplinkProtected`] when primary-uplink protection evidence is absent or the
    /// adapter is matched by `protected_ids` (including IPv6-only adapters without an IPv4 index).
    pub fn merge_wlan_interface(
        &self,
        nic_id: String,
        wlan_description: String,
        wlan_state: i32,
        radio_powered: bool,
        managed_ssid: Option<String>,
    ) -> WifiInterfaceInfo {
        let adapter_ip = self.find_adapter(&nic_id);
        let mut info = merge_wlan_and_ip_interface(
            nic_id,
            wlan_description,
            wlan_state,
            radio_powered,
            adapter_ip,
            &self.protected_ifs,
            managed_ssid,
        );
        if info.is_physical_wifi
            && (!self.has_primary_uplink_protection() || self.protected_ids.contains(&info.nic_id))
        {
            info.is_primary_uplink = true;
            info.role = WifiNicRole::UplinkProtected;
        }
        info
    }

    pub fn find_adapter(&self, canonical_nic: &str) -> Option<&AdapterIpSnapshot> {
        let key = canonical_nic_key(canonical_nic);
        self.adapters
            .iter()
            .find(|a| canonical_nic_key(&a.nic_id).eq_ignore_ascii_case(&key))
    }

    fn candidate_if_indices(
        &self,
        canonical_nic: &str,
        fallback_if_index: Option<u32>,
    ) -> Vec<u32> {
        let mut out = Vec::with_capacity(3);
        if let Some(live) = self.find_adapter(canonical_nic) {
            if live.if_index != 0 {
                out.push(live.if_index);
            }
            if live.ipv6_if_index != 0 && !out.contains(&live.ipv6_if_index) {
                out.push(live.ipv6_if_index);
            }
        }
        if let Some(fb) = fallback_if_index
            && fb != 0
            && !out.contains(&fb)
        {
            out.push(fb);
        }
        out
    }

    /// Returns `true` when `canonical_nic` currently carries any IPv4 `0.0.0.0/0` default route.
    pub fn has_any_v4_default_route_for(
        &self,
        canonical_nic: &str,
        fallback_if_index: Option<u32>,
    ) -> bool {
        let indices = self.candidate_if_indices(canonical_nic, fallback_if_index);
        self.default_routes
            .iter()
            .any(|r| r.if_index != 0 && indices.contains(&r.if_index))
    }

    /// Returns `true` when `canonical_nic` currently carries any IPv6 `::/0` default route.
    pub fn has_any_v6_default_route_for(
        &self,
        canonical_nic: &str,
        fallback_if_index: Option<u32>,
    ) -> bool {
        let indices = self.candidate_if_indices(canonical_nic, fallback_if_index);
        self.default_routes_v6
            .iter()
            .any(|r| r.if_index != 0 && indices.contains(&r.if_index))
    }

    /// Returns `true` when `canonical_nic` currently carries any IPv4 or IPv6 default route.
    pub fn has_any_default_route_for(
        &self,
        canonical_nic: &str,
        fallback_if_index: Option<u32>,
    ) -> bool {
        self.has_any_v4_default_route_for(canonical_nic, fallback_if_index)
            || self.has_any_v6_default_route_for(canonical_nic, fallback_if_index)
    }

    /// Resolves a safe IPv4 `if_index` for `canonical_nic` without colliding with any protected
    /// interface or any other live adapter whose OS index may have been recycled.
    pub fn resolve_safe_if_index(
        &self,
        canonical_nic: &str,
        fallback_if_index: Option<u32>,
    ) -> Option<u32> {
        let key = canonical_nic_key(canonical_nic);
        if let Some(live) = self.find_adapter(&key) {
            return (live.if_index != 0).then_some(live.if_index);
        }
        let idx = fallback_if_index.filter(|&i| i != 0)?;
        if self.protected_ifs.contains(&idx) {
            return None;
        }
        if self
            .adapters
            .iter()
            .any(|a| a.if_index == idx && !canonical_nic_key(&a.nic_id).eq_ignore_ascii_case(&key))
        {
            return None;
        }
        Some(idx)
    }

    /// Returns `true` when `canonical_nic` must be protected as a primary uplink.
    pub fn is_nic_protected(
        &self,
        canonical_nic: &str,
        fallback_if_index: Option<u32>,
        allow_isolated_self_rollback: bool,
    ) -> bool {
        let key = canonical_nic_key(canonical_nic);
        let live_adapter = self.find_adapter(&key);
        let live_if = live_adapter.map(|a| a.if_index).filter(|&i| i != 0);
        let live_v6_if = live_adapter.map(|a| a.ipv6_if_index).filter(|&i| i != 0);

        // 1. Explicit protected NIC identifiers always win.
        if self.hint.protected_nic_ids.iter().any(|id| {
            let trimmed = canonical_nic_key(id);
            !trimmed.is_empty()
                && (trimmed.eq_ignore_ascii_case(&key)
                    || live_adapter.is_some_and(|a| {
                        trimmed.eq_ignore_ascii_case(&a.friendly_name)
                            || trimmed.eq_ignore_ascii_case(&a.description)
                    }))
        }) {
            return true;
        }

        // 2. Explicit protected `if_index`, `GetBestRoute2` peer route, or `GetBestInterfaceEx` always wins.
        for idx in [live_if, live_v6_if, fallback_if_index]
            .into_iter()
            .flatten()
        {
            let matched_peer_probe = self
                .peer_route_probes
                .contains(&WindowsPeerRouteProbe::Interface(idx));
            if idx != 0
                && (self.hint.protected_if_indices.contains(&idx)
                    || self.best_platform_if == Some(idx)
                    || matched_peer_probe)
            {
                return true;
            }
        }

        if !allow_isolated_self_rollback {
            if self.protected_ids.contains(&key) {
                return true;
            }
            if live_if.is_some_and(|idx| self.protected_ifs.contains(&idx))
                || live_v6_if.is_some_and(|idx| self.protected_ifs.contains(&idx))
                || fallback_if_index.is_some_and(|idx| self.protected_ifs.contains(&idx))
            {
                return true;
            }
            return false;
        }

        // 3. Even during rollback/managed disconnect, protect a NIC that holds any IPv6 default
        //    route (Windows isolation never touches IPv6), a non-isolated lowest-metric IPv4
        //    default route, or is the sole adapter owning the platform WS IPv4.
        if self.has_any_v6_default_route_for(&key, fallback_if_index) {
            return true;
        }

        if let Some(idx) = live_if.or(fallback_if_index)
            && self.is_lowest_metric_default_route(idx)
        {
            let is_isolated_metric =
                live_adapter.is_some_and(|a| a.ipv4_metric >= ISOLATED_INTERFACE_METRIC);
            if !is_isolated_metric {
                return true;
            }
        }

        if let Some(adapter) = live_adapter {
            let hint_ips: Vec<_> = self
                .hint
                .platform_local_ip
                .into_iter()
                .chain(self.hint.uplink_ipv4_addrs.iter().copied())
                .filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
                .collect();
            for ip in hint_ips {
                if adapter.ipv4_addrs.iter().any(|c| c.addr == ip) {
                    let another_adapter_owns_ip = self.adapters.iter().any(|other| {
                        !canonical_nic_key(&other.nic_id).eq_ignore_ascii_case(&key)
                            && other.ipv4_addrs.iter().any(|c| c.addr == ip)
                    });
                    if !another_adapter_owns_ip {
                        return true;
                    }
                }
            }
        }

        false
    }

    /// Classifies the medium carrying this host's primary platform uplink (`Wired`, `Wireless`, or
    /// `Unknown` fail-closed).
    pub fn classify_primary_uplink(&self, wlan_nic_ids: &HashSet<String>) -> PrimaryUplinkKind {
        classify_windows_primary_uplink(self, wlan_nic_ids)
    }

    fn is_lowest_metric_default_route(&self, if_index: u32) -> bool {
        if_index != 0 && lowest_metric_default_if_set(&self.default_routes).contains(&if_index)
    }
}

fn check_windows_uplink_gate(snap: &UplinkProtectionSnapshot) -> WifiResult<()> {
    match snap.classify_primary_uplink(&snap.wlan_nic_ids) {
        PrimaryUplinkKind::Wired => Ok(()),
        PrimaryUplinkKind::Wireless => Err(WifiError::WirelessUplinkDisabled),
        PrimaryUplinkKind::Unknown => Err(WifiError::UplinkUnknown),
    }
}

/// Fail-closed pre-flight guard for `WlanScan` on Windows.
pub fn guard_windows_scan<'a>(
    canonical_nic: &str,
    snapshot: WifiResult<&'a UplinkProtectionSnapshot>,
) -> WifiResult<&'a AdapterIpSnapshot> {
    let snap = snapshot?;
    if !snap.has_primary_uplink_protection() {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，已拒绝执行直连扫描".into(),
        ));
    }
    let key = canonical_nic_key(canonical_nic);
    if snap.is_nic_protected(&key, None, false) {
        return Err(WifiError::PermissionDenied(
            "禁止在主上行网卡上执行直连扫描".into(),
        ));
    }
    check_windows_uplink_gate(snap)?;
    snap.find_adapter(&key).ok_or(WifiError::NicNotFound(key))
}

/// Fail-closed pre-flight guard for read-only location permission probes on Windows.
pub fn guard_windows_location_probe<'a>(
    canonical_nic: &str,
    snapshot: WifiResult<&'a UplinkProtectionSnapshot>,
) -> WifiResult<&'a AdapterIpSnapshot> {
    let snap = snapshot?;
    if !snap.has_primary_uplink_protection() {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，已拒绝探测位置权限".into(),
        ));
    }
    let key = canonical_nic_key(canonical_nic);
    if snap.is_nic_protected(&key, None, false) {
        return Err(WifiError::PermissionDenied(
            "禁止在主上行网卡上探测位置权限".into(),
        ));
    }
    check_windows_uplink_gate(snap)?;
    snap.find_adapter(&key).ok_or(WifiError::NicNotFound(key))
}

/// Fail-closed pre-flight guard for `connect` (`SetIpInterfaceEntry`, `SetInterfaceDnsSettings`,
/// `WlanConnect`, `WlanSetInterface`) on Windows.
pub fn guard_windows_connect<'a>(
    canonical_nic: &str,
    snapshot: WifiResult<&'a UplinkProtectionSnapshot>,
) -> WifiResult<&'a AdapterIpSnapshot> {
    let snap = snapshot?;
    if !snap.has_primary_uplink_protection() {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，已拒绝接管无线网卡".into(),
        ));
    }
    let key = canonical_nic_key(canonical_nic);
    if snap.is_nic_protected(&key, None, false) {
        return Err(WifiError::PermissionDenied("禁止接管主上行网卡".into()));
    }
    check_windows_uplink_gate(snap)?;
    snap.find_adapter(&key).ok_or(WifiError::NicNotFound(key))
}

/// Defense-in-depth guard executed immediately before post-DHCP `DeleteIpForwardEntry2` and
/// `SetInterfaceDnsSettings` calls inside `wait_for_dhcp_and_enforce_isolation`.
pub fn verify_post_dhcp_nic_not_protected(
    canonical_nic: &str,
    if_index: u32,
    effective_hint: &UplinkHint,
) -> WifiResult<()> {
    if !effective_hint.identifies_interface() {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，禁止修改网卡路由或 DNS 配置".into(),
        ));
    }
    let key = canonical_nic_key(canonical_nic);
    let protected_by_if = if_index != 0 && effective_hint.protected_if_indices.contains(&if_index);
    let protected_by_id = effective_hint
        .protected_nic_ids
        .iter()
        .any(|id| canonical_nic_key(id).eq_ignore_ascii_case(&key));
    if protected_by_if || protected_by_id {
        return Err(WifiError::PermissionDenied(
            "禁止修改主上行网卡的路由或 DNS 配置".into(),
        ));
    }
    Ok(())
}

#[path = "windows_guard_ops.rs"]
mod ops;
pub use ops::{
    WindowsAssociationMatch, WindowsExpectedAssociation, WindowsLiveAssociation, WindowsNicOps,
    WindowsRestoreOpOutcome, classify_windows_live_association, execute_guarded_disconnect,
    execute_guarded_recover,
};

#[cfg(test)]
#[path = "windows_guard_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "windows_guard_e1_tests.rs"]
mod e1_tests;
