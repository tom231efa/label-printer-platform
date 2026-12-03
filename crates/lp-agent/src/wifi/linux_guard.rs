//! Pure fail-closed primary-uplink guards and disconnect planner for the Linux NetworkManager
//! Wi-Fi Direct backend. Kept free of D-Bus I/O so every decision path is unit-tested offline.

use crate::wifi::{
    Ipv4Cidr, PlatformPeerState, PrimaryUplinkKind, UplinkHint, WifiDisconnectOutcome, WifiError,
    WifiLinkState, WifiNicRole, WifiResult,
    linux::{
        TrackedNmConnection,
        dbus::ResolvedWifiDevice,
        net::{
            LinuxLiveRouteSnapshot, LinuxPeerRouteOutcome, LinuxSysfsNicEvidence,
            classify_sysfs_medium, is_known_wireless_sysfs, is_proven_physical_wired_ethernet,
            lowest_metric_linux_default_routes,
        },
        nm::{
            NM_DEVICE_STATE_ACTIVATED, NM_DEVICE_STATE_IP_CHECK, NM_DEVICE_STATE_IP_CONFIG,
            NM_DEVICE_STATE_SECONDARIES, classify_nm_device_medium, device_is_primary_uplink,
            is_agent_managed_connection_id,
        },
        scan::{ActiveConnectionSnapshot, ManagerSnapshot},
    },
};
use std::{collections::HashSet, net::SocketAddr};
use zbus::OwnedObjectPath;

/// Lightweight summary of any NetworkManager device (wired, wireless, virtual, etc.) used to
/// classify the host's primary uplink medium offline without D-Bus I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxDeviceSummary {
    pub path: String,
    pub device_type: u32,
    pub interface: String,
    pub if_index: Option<u32>,
    pub nm_state: u32,
    pub real: bool,
    pub ipv4_addrs: Vec<Ipv4Cidr>,
    /// Physical hardware evidence from `/sys/class/net/<interface>` (required to prove `Wired`).
    pub sysfs_evidence: Option<LinuxSysfsNicEvidence>,
}

fn is_nm_device_active(nm_state: u32) -> bool {
    matches!(
        nm_state,
        NM_DEVICE_STATE_IP_CONFIG
            | NM_DEVICE_STATE_IP_CHECK
            | NM_DEVICE_STATE_SECONDARIES
            | NM_DEVICE_STATE_ACTIVATED
    )
}

fn device_matches_uplink_hint(dev: &LinuxDeviceSummary, hint: &UplinkHint) -> bool {
    if hint
        .protected_nic_ids
        .iter()
        .any(|id| !id.trim().is_empty() && id.trim().eq_ignore_ascii_case(&dev.interface))
    {
        return true;
    }
    if dev
        .if_index
        .is_some_and(|idx| hint.protected_if_indices.contains(&idx))
    {
        return true;
    }
    if let Some(SocketAddr::V6(v6)) = hint.effective_local_addr()
        && v6.scope_id() != 0
        && dev.if_index == Some(v6.scope_id())
    {
        return true;
    }
    if let Some(ip) = hint.platform_local_ip
        && !ip.is_unspecified()
        && !ip.is_loopback()
        && dev.ipv4_addrs.iter().any(|c| c.addr == ip)
    {
        return true;
    }
    hint.uplink_ipv4_addrs.iter().any(|ip| {
        !ip.is_unspecified() && !ip.is_loopback() && dev.ipv4_addrs.iter().any(|c| c.addr == *ip)
    })
}

fn classify_device_summary(
    dev: &LinuxDeviceSummary,
    live_routes: Option<&LinuxLiveRouteSnapshot>,
) -> PrimaryUplinkKind {
    let sysfs = dev
        .sysfs_evidence
        .as_ref()
        .or_else(|| live_routes.and_then(|lr| lr.sysfs_by_if.get(&dev.interface)));
    if sysfs.is_some_and(is_known_wireless_sysfs) {
        return PrimaryUplinkKind::Wireless;
    }
    match classify_nm_device_medium(dev.device_type, dev.real, &dev.interface) {
        PrimaryUplinkKind::Wireless => PrimaryUplinkKind::Wireless,
        PrimaryUplinkKind::Wired => {
            if sysfs.is_some_and(is_proven_physical_wired_ethernet) {
                PrimaryUplinkKind::Wired
            } else {
                PrimaryUplinkKind::Unknown
            }
        }
        PrimaryUplinkKind::Unknown => PrimaryUplinkKind::Unknown,
    }
}

fn classify_device_set(
    matched: &[&LinuxDeviceSummary],
    live_routes: Option<&LinuxLiveRouteSnapshot>,
) -> PrimaryUplinkKind {
    if matched.is_empty() {
        return PrimaryUplinkKind::Unknown;
    }
    let mut all_wired = true;
    for dev in matched {
        match classify_device_summary(dev, live_routes) {
            PrimaryUplinkKind::Wireless => return PrimaryUplinkKind::Wireless,
            PrimaryUplinkKind::Wired => {}
            PrimaryUplinkKind::Unknown => all_wired = false,
        }
    }
    if all_wired {
        PrimaryUplinkKind::Wired
    } else {
        PrimaryUplinkKind::Unknown
    }
}

fn classify_kernel_interface(
    if_index: u32,
    if_name: Option<&str>,
    devices: &[LinuxDeviceSummary],
    live_routes: &LinuxLiveRouteSnapshot,
) -> PrimaryUplinkKind {
    if let Some(dev) = devices.iter().find(|d| {
        (if_index != 0 && d.if_index == Some(if_index))
            || if_name.is_some_and(|n| !n.is_empty() && d.interface.eq_ignore_ascii_case(n))
    }) {
        let sysfs_up = dev
            .sysfs_evidence
            .as_ref()
            .or_else(|| live_routes.sysfs_by_if.get(&dev.interface))
            .is_some_and(|ev| {
                ev.operstate
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("up"))
                    && ev.carrier == Some(1)
            });
        if !is_nm_device_active(dev.nm_state) && !sysfs_up {
            return PrimaryUplinkKind::Unknown;
        }
        return classify_device_summary(dev, Some(live_routes));
    }
    if let Some(name) = if_name
        && let Some(ev) = live_routes.sysfs_by_if.get(name)
    {
        return classify_sysfs_medium(ev);
    }
    PrimaryUplinkKind::Unknown
}

fn classify_default_routes_uplink(
    snapshot: &ManagerSnapshot,
    devices: &[LinuxDeviceSummary],
    live_routes: Option<&LinuxLiveRouteSnapshot>,
) -> PrimaryUplinkKind {
    let mut saw_any = false;
    let mut all_wired = true;

    if let Some(lr) = live_routes {
        for r in lowest_metric_linux_default_routes(&lr.default_routes) {
            saw_any = true;
            match classify_kernel_interface(r.if_index, r.if_name.as_deref(), devices, lr) {
                PrimaryUplinkKind::Wireless => return PrimaryUplinkKind::Wireless,
                PrimaryUplinkKind::Wired => {}
                PrimaryUplinkKind::Unknown => all_wired = false,
            }
        }
    }

    for ac in snapshot
        .active_details
        .iter()
        .filter(|ac| ac.is_primary || ac.default4 || ac.default6)
    {
        for dev_path in &ac.devices {
            saw_any = true;
            let Some(dev) = devices.iter().find(|d| d.path == dev_path.as_str()) else {
                all_wired = false;
                continue;
            };
            match classify_device_summary(dev, live_routes) {
                PrimaryUplinkKind::Wireless => return PrimaryUplinkKind::Wireless,
                PrimaryUplinkKind::Wired => {}
                PrimaryUplinkKind::Unknown => all_wired = false,
            }
        }
    }

    if !saw_any && !snapshot.protected_device_paths.is_empty() {
        let mut matched = Vec::with_capacity(snapshot.protected_device_paths.len());
        for dev_path in &snapshot.protected_device_paths {
            let Some(dev) = devices.iter().find(|d| d.path == dev_path.as_str()) else {
                return PrimaryUplinkKind::Unknown;
            };
            matched.push(dev);
        }
        return classify_device_set(&matched, live_routes);
    }

    if saw_any && all_wired {
        PrimaryUplinkKind::Wired
    } else {
        PrimaryUplinkKind::Unknown
    }
}

/// Classifies the medium carrying this Linux host's platform uplink (`Wired`, `Wireless`, or
/// `Unknown` fail-closed) from a live NetworkManager snapshot, live Netlink route snapshot,
/// sysfs physical-NIC evidence, and optional [`UplinkHint`].
pub(crate) fn classify_linux_primary_uplink_with_routes(
    snapshot: &ManagerSnapshot,
    devices: &[LinuxDeviceSummary],
    uplink_hint: Option<&UplinkHint>,
    live_routes: Option<&LinuxLiveRouteSnapshot>,
) -> PrimaryUplinkKind {
    // 1. Live kernel route(s) for actual platform peer address(es) are authoritative.
    if let Some(lr) = live_routes
        && !lr.peer_routes.is_empty()
    {
        let mut all_external_wired = true;
        let mut needs_default_fallback = false;
        for outcome in &lr.peer_routes {
            match outcome {
                LinuxPeerRouteOutcome::LocalHost => {
                    needs_default_fallback = true;
                }
                LinuxPeerRouteOutcome::Unresolved => {
                    all_external_wired = false;
                }
                LinuxPeerRouteOutcome::Interface { if_index, if_name } => {
                    match classify_kernel_interface(*if_index, if_name.as_deref(), devices, lr) {
                        PrimaryUplinkKind::Wireless => return PrimaryUplinkKind::Wireless,
                        PrimaryUplinkKind::Wired => {}
                        PrimaryUplinkKind::Unknown => all_external_wired = false,
                    }
                }
            }
        }
        if !all_external_wired {
            return PrimaryUplinkKind::Unknown;
        }
        if needs_default_fallback {
            return classify_default_routes_uplink(snapshot, devices, Some(lr));
        }
        return PrimaryUplinkKind::Wired;
    }

    let peer_state = uplink_hint
        .map(UplinkHint::effective_peer_state)
        .unwrap_or(PlatformPeerState::Unknown);

    // 2. Concrete local-interface hint when no peer route lookup was supplied.
    if let Some(hint) = uplink_hint
        && hint.identifies_interface()
    {
        let mut active_matched = Vec::new();
        let mut any_matched = false;
        for dev in devices {
            if device_matches_uplink_hint(dev, hint) {
                any_matched = true;
                if is_nm_device_active(dev.nm_state) {
                    active_matched.push(dev);
                }
            }
        }
        if !active_matched.is_empty() {
            return classify_device_set(&active_matched, live_routes);
        }
        if peer_state != PlatformPeerState::LocalHost {
            // If the previously matched wired NIC just went down, detect failover to a wireless
            // default route while NEVER allowing a default wired route to prove `Wired`.
            if any_matched
                && classify_default_routes_uplink(snapshot, devices, live_routes)
                    == PrimaryUplinkKind::Wireless
            {
                return PrimaryUplinkKind::Wireless;
            }
            return PrimaryUplinkKind::Unknown;
        }
    }

    // 3. Default internet route(s) ONLY when the platform peer is positively proven to be on this
    //    local host (`PlatformPeerState::LocalHost`). Unknown/failed DNS or unresolved external
    //    peers fail closed as `Unknown`.
    if peer_state == PlatformPeerState::LocalHost {
        classify_default_routes_uplink(snapshot, devices, live_routes)
    } else {
        PrimaryUplinkKind::Unknown
    }
}

/// Convenience wrapper without live Netlink routes (used by unit tests that construct pure NM
/// fixtures without peer routes).
#[cfg(test)]
pub(super) fn classify_linux_primary_uplink(
    snapshot: &ManagerSnapshot,
    devices: &[LinuxDeviceSummary],
    uplink_hint: Option<&UplinkHint>,
) -> PrimaryUplinkKind {
    classify_linux_primary_uplink_with_routes(snapshot, devices, uplink_hint, None)
}

/// Pure primary-uplink and role classification for one Linux NetworkManager Wi-Fi device.
///
/// Fails closed to `(true, WifiNicRole::UplinkProtected)` for physical Wi-Fi NICs when
/// primary-uplink protection evidence is absent.
#[allow(clippy::too_many_arguments)]
pub(super) fn classify_linux_wifi_device(
    snapshot: &ManagerSnapshot,
    dev_path: &str,
    interface: &str,
    if_index: Option<u32>,
    ipv4_addrs: &[Ipv4Cidr],
    is_physical_wifi: bool,
    powered: bool,
    link_state: WifiLinkState,
    is_agent_active: bool,
    uplink_hint: Option<&UplinkHint>,
) -> (bool, WifiNicRole) {
    let matched_uplink = device_is_primary_uplink(
        dev_path,
        interface,
        if_index,
        ipv4_addrs,
        is_agent_active,
        &snapshot.protected_device_paths,
        uplink_hint,
    );
    let is_primary_uplink =
        matched_uplink || (is_physical_wifi && !snapshot.has_primary_uplink_evidence(uplink_hint));
    let role = if !is_physical_wifi {
        WifiNicRole::VirtualIgnored
    } else if is_primary_uplink {
        WifiNicRole::UplinkProtected
    } else if !powered {
        WifiNicRole::PoweredOff
    } else if link_state == WifiLinkState::Connected && !is_agent_active {
        WifiNicRole::BusyUserWifi
    } else {
        WifiNicRole::Eligible
    };
    (is_primary_uplink, role)
}

/// Fail-closed pre-flight guard for Linux `RequestScan`.
pub(crate) fn guard_linux_scan(
    snapshot: &ManagerSnapshot,
    dev: &ResolvedWifiDevice,
    primary_uplink: PrimaryUplinkKind,
    uplink_hint: Option<&UplinkHint>,
) -> WifiResult<()> {
    if !snapshot.has_primary_uplink_evidence(uplink_hint) {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，已拒绝执行直连扫描".into(),
        ));
    }
    if dev.is_primary_uplink {
        return Err(WifiError::PermissionDenied(
            "禁止在主上行网卡上执行直连扫描".into(),
        ));
    }
    match primary_uplink {
        PrimaryUplinkKind::Wired => Ok(()),
        PrimaryUplinkKind::Wireless => Err(WifiError::WirelessUplinkDisabled),
        PrimaryUplinkKind::Unknown => Err(WifiError::UplinkUnknown),
    }
}

/// Fail-closed pre-flight guard for Linux `AddAndActivateConnection2`.
pub(crate) fn guard_linux_connect(
    snapshot: &ManagerSnapshot,
    dev: &ResolvedWifiDevice,
    primary_uplink: PrimaryUplinkKind,
    uplink_hint: Option<&UplinkHint>,
) -> WifiResult<()> {
    if !snapshot.has_primary_uplink_evidence(uplink_hint) {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，已拒绝接管无线网卡".into(),
        ));
    }
    if dev.is_primary_uplink {
        return Err(WifiError::PermissionDenied("禁止接管主上行网卡".into()));
    }
    match primary_uplink {
        PrimaryUplinkKind::Wired => Ok(()),
        PrimaryUplinkKind::Wireless => Err(WifiError::WirelessUplinkDisabled),
        PrimaryUplinkKind::Unknown => Err(WifiError::UplinkUnknown),
    }
}

/// Fail-closed pre-flight guard for Linux startup/setup leftover state recovery (`DeactivateConnection`
/// and volatile settings `Delete`). Requires BOTH live primary-uplink protection evidence AND a
/// confirmed wired primary uplink; under wireless or unknown uplink returns `Err` with zero writes.
pub(crate) fn guard_linux_recover(
    snapshot: &ManagerSnapshot,
    primary_uplink: PrimaryUplinkKind,
    uplink_hint: Option<&UplinkHint>,
) -> WifiResult<()> {
    if !snapshot.has_primary_uplink_evidence(uplink_hint) {
        return Err(WifiError::UplinkUnknown);
    }
    match primary_uplink {
        PrimaryUplinkKind::Wired => Ok(()),
        PrimaryUplinkKind::Wireless => Err(WifiError::WirelessUplinkDisabled),
        PrimaryUplinkKind::Unknown => Err(WifiError::UplinkUnknown),
    }
}

/// Pure planned D-Bus cleanup actions for [`crate::wifi::linux::LinuxWifiDirectBackend::disconnect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxDisconnectPlan {
    pub remove_tracked: bool,
    pub deactivate: Vec<(OwnedObjectPath, Option<OwnedObjectPath>)>,
    pub outcome: WifiDisconnectOutcome,
}

/// Computes fail-closed disconnect actions for one Linux Wi-Fi NIC without executing D-Bus writes.
///
/// Ownership invariants:
/// - ONLY deactivates the exact activation instance recorded in `tracked` (verifying active
///   connection path, `Id`, `Uuid`, `Connection` settings path, and attached `Devices`).
/// - NEVER deactivates an unrelated connection solely because its `Id` starts with `lp-agent-wd-`.
/// - When THIS agent's exact tracked activation unexpectedly carries `Default=true` or
///   `Default6=true` (while NOT `PrimaryConnection`), safely reclaims it ONLY when independent
///   primary-uplink evidence proves another interface is primary and this device does not match
///   `uplink_hint` or any other protected connection; otherwise refuses with `PermissionDenied`.
pub(crate) fn plan_linux_disconnect(
    snapshot: &ManagerSnapshot,
    nic_id: &str,
    dev: Option<&ResolvedWifiDevice>,
    tracked: Option<&TrackedNmConnection>,
    uplink_hint: Option<&UplinkHint>,
) -> WifiResult<LinuxDisconnectPlan> {
    if dev.is_none() && tracked.is_none() {
        return Err(WifiError::NicNotFound(nic_id.to_owned()));
    }

    // Fail-closed: NEVER disconnect or deactivate any connection when primary-uplink protection
    // evidence is absent. Keep state intact until uplink identity is known.
    if !snapshot.has_primary_uplink_evidence(uplink_hint) {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，禁止断开无线连接".into(),
        ));
    }

    let live_ac = dev.and_then(|d| d.active_connection.as_ref());

    let Some(entry) = tracked else {
        // This agent did NOT record an activation on `nic_id`: NEVER deactivate any connection
        // (even one carrying the `lp-agent-wd-` prefix).
        if dev.is_some_and(|d| d.is_primary_uplink) {
            return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
        }
        return Ok(LinuxDisconnectPlan {
            remove_tracked: false,
            deactivate: Vec::new(),
            outcome: if live_ac.is_some() {
                WifiDisconnectOutcome::SupersededByOtherConnection
            } else {
                WifiDisconnectOutcome::Cleaned
            },
        });
    };

    // If the live device exists and is attached to a DIFFERENT active connection (whether a user
    // Wi-Fi network or an unrelated `lp-agent-wd-*` activation), perform ZERO D-Bus writes.
    if let Some(d) = dev {
        if d.path != entry.device_path {
            return Ok(LinuxDisconnectPlan {
                remove_tracked: true,
                deactivate: Vec::new(),
                outcome: WifiDisconnectOutcome::SupersededByOtherConnection,
            });
        }
        if let Some(ac_path) = live_ac
            && *ac_path != entry.active_connection_path
        {
            return Ok(LinuxDisconnectPlan {
                remove_tracked: true,
                deactivate: Vec::new(),
                outcome: WifiDisconnectOutcome::SupersededByOtherConnection,
            });
        }
    }

    // Verify exact activation-instance ownership across path, Id, Uuid, settings path, and device.
    let matched_ac = snapshot
        .active_details
        .iter()
        .find(|ac| ac.matches_tracked(entry));

    let Some(ac) = matched_ac else {
        if dev.is_some_and(|d| d.is_primary_uplink) {
            return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
        }
        return Ok(LinuxDisconnectPlan {
            remove_tracked: true,
            deactivate: Vec::new(),
            outcome: if live_ac.is_some() {
                WifiDisconnectOutcome::SupersededByOtherConnection
            } else {
                WifiDisconnectOutcome::Cleaned
            },
        });
    };

    // Never deactivate the host's active PrimaryConnection.
    if ac.is_primary
        || snapshot
            .primary_connection
            .as_ref()
            .is_some_and(|p| *p == ac.path)
    {
        return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
    }

    // Compute primary-uplink protection excluding THIS exact tracked activation so we can
    // distinguish "real primary uplink" from "our own secondary activation leaked Default=true".
    let other_protected_devs =
        snapshot.protected_device_paths_excluding(entry.active_connection_path.as_str());
    let dev_protected_by_other_or_hint = match dev {
        Some(d) => device_is_primary_uplink(
            d.path.as_str(),
            &d.interface,
            d.if_index,
            &d.ipv4_addrs,
            true,
            &other_protected_devs,
            uplink_hint,
        ),
        None => {
            other_protected_devs.contains(entry.device_path.as_str())
                || uplink_hint.is_some_and(|h| {
                    h.protected_nic_ids
                        .iter()
                        .any(|id| !id.trim().is_empty() && id.trim().eq_ignore_ascii_case(nic_id))
                })
        }
    };
    if dev_protected_by_other_or_hint {
        return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
    }

    // If our own exact tracked activation unexpectedly carries `Default=true` or `Default6=true`,
    // only reclaim it when independent primary-uplink evidence proves ANOTHER interface carries
    // the host uplink (never cutting off a host with no other uplink evidence).
    if ac.default4 || ac.default6 {
        let has_other_uplink = !other_protected_devs.is_empty()
            || uplink_hint.is_some_and(UplinkHint::identifies_interface);
        if !has_other_uplink {
            return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
        }
    }

    let safe_settings = (!snapshot.is_settings_path_protected_by_other(
        entry.settings_path.as_str(),
        entry.active_connection_path.as_str(),
    ))
    .then(|| entry.settings_path.clone());

    Ok(LinuxDisconnectPlan {
        remove_tracked: true,
        deactivate: vec![(entry.active_connection_path.clone(), safe_settings)],
        outcome: WifiDisconnectOutcome::Cleaned,
    })
}

/// Counts agent-managed (`lp-agent-wd-*`) leftover active connections that were skipped because
/// they are currently primary, carry default routes, or are attached to a protected device,
/// excluding active connections currently in use by this running agent process.
pub(crate) fn count_skipped_leftover_active_connections_excluding_in_use(
    snapshot: &ManagerSnapshot,
    extra_protected_device_paths: &HashSet<String>,
    excluded_in_use_ac_paths: &HashSet<String>,
    excluded_in_use_device_paths: &HashSet<String>,
) -> usize {
    let total = snapshot
        .active_details
        .iter()
        .filter(|ac| {
            ac.id.as_deref().is_some_and(is_agent_managed_connection_id)
                && !excluded_in_use_ac_paths.contains(ac.path.as_str())
                && !ac
                    .devices
                    .iter()
                    .any(|d| excluded_in_use_device_paths.contains(d.as_str()))
        })
        .count();
    let eligible = select_leftover_active_connections_excluding_in_use(
        snapshot,
        extra_protected_device_paths,
        excluded_in_use_ac_paths,
        excluded_in_use_device_paths,
    )
    .len();
    total.saturating_sub(eligible)
}

pub(crate) fn select_leftover_active_connections_excluding_in_use<'a>(
    snapshot: &'a ManagerSnapshot,
    extra_protected_device_paths: &HashSet<String>,
    excluded_in_use_ac_paths: &HashSet<String>,
    excluded_in_use_device_paths: &HashSet<String>,
) -> Vec<&'a ActiveConnectionSnapshot> {
    snapshot
        .active_details
        .iter()
        .filter(|ac| {
            !ac.is_primary
                && !ac.default4
                && !ac.default6
                && ac.id.as_deref().is_some_and(is_agent_managed_connection_id)
                && !excluded_in_use_ac_paths.contains(ac.path.as_str())
                && !ac.devices.iter().any(|d| {
                    snapshot.protected_device_paths.contains(d.as_str())
                        || extra_protected_device_paths.contains(d.as_str())
                        || excluded_in_use_device_paths.contains(d.as_str())
                })
        })
        .collect()
}

#[cfg(test)]
pub(super) fn select_leftover_active_connections<'a>(
    snapshot: &'a ManagerSnapshot,
    extra_protected_device_paths: &HashSet<String>,
) -> Vec<&'a ActiveConnectionSnapshot> {
    let empty = HashSet::new();
    select_leftover_active_connections_excluding_in_use(
        snapshot,
        extra_protected_device_paths,
        &empty,
        &empty,
    )
}
