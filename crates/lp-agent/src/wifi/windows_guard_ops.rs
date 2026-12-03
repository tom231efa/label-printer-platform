//! Injectable Windows disconnect and startup/shutdown crash-recovery orchestration.
//!
//! Kept free of Win32 FFI calls so every fail-closed decision path can be unit-tested on Linux.

use super::{UplinkHintCache, UplinkProtectionSnapshot, check_windows_uplink_gate};
use crate::{
    agent_info, agent_warn,
    wifi::{
        UplinkHint, WifiDisconnectOutcome, WifiError, WifiResult,
        permit::WifiWritePermit,
        windows_ip::{
            ISOLATED_INTERFACE_METRIC, RestoreAction, WindowsDnsSnapshot,
            WindowsIpInterfaceSnapshot, WindowsNicRestoreEntry, WindowsNicRestoreStore,
            WindowsRestoreLoadOutcome, build_restore_plan_excluding_in_use, canonical_nic_key,
        },
        windows_profile::TEMP_PROFILE_NAME_PREFIX,
    },
};
use std::collections::{HashMap, HashSet};

/// Cross-platform outcome of restoring one Windows IP or DNS interface setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowsRestoreOpOutcome {
    Applied,
    MissingInterface,
    Failed(WifiError),
}

/// Live OS 802.11 association state read directly from Windows `WlanQueryInterface`
/// (never synthesized from cached `self.managed` or adapter IP addresses).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowsLiveAssociation {
    /// Interface is disconnected, not ready, or has no active 802.11 association.
    Disconnected,
    /// Interface is currently associated according to `wlan_intf_opcode_current_connection`.
    Associated {
        is_temporary_profile: bool,
        profile_name: String,
        ssid: String,
        bssid: Option<String>,
    },
    /// Interface appears connected (or state could not be read), yet current-connection attributes
    /// could not be verified (for example `ERROR_ACCESS_DENIED` under Win11 location privacy).
    Unverifiable(String),
}

/// Expected agent-owned association identity recorded when this agent initiated the connection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowsExpectedAssociation<'a> {
    pub profile_name: Option<&'a str>,
    pub ssid: Option<&'a str>,
    pub bssid: Option<&'a str>,
}

/// Classification of a live Windows WLAN association against the agent's recorded connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsAssociationMatch {
    /// Confirmed still associated with the agent's own temporary profile connection.
    MatchesAgent,
    /// Interface is no longer associated with any network (disconnect can be skipped while IP/DNS
    /// baseline restoration still completes).
    AlreadyDisconnected,
    /// Interface is now associated with another (user or non-matching) network/profile: perform
    /// ZERO NIC writes so the user's Wi-Fi stays intact; preserve any persisted interface-level
    /// restore baseline as pending restoration until the NIC is no longer occupied.
    SupersededByOther,
    /// Could not positively verify current association while connected: fail closed with ZERO NIC
    /// writes and preserve restore record for later retry.
    Unverifiable,
}

/// Classifies a live Windows WLAN association against the agent's recorded connection metadata.
pub fn classify_windows_live_association(
    live: &WindowsLiveAssociation,
    expected: &WindowsExpectedAssociation<'_>,
) -> WindowsAssociationMatch {
    match live {
        WindowsLiveAssociation::Disconnected => WindowsAssociationMatch::AlreadyDisconnected,
        WindowsLiveAssociation::Unverifiable(_) => WindowsAssociationMatch::Unverifiable,
        WindowsLiveAssociation::Associated {
            is_temporary_profile,
            profile_name,
            ssid,
            bssid,
        } => {
            if !*is_temporary_profile || !profile_name.starts_with(TEMP_PROFILE_NAME_PREFIX) {
                return WindowsAssociationMatch::SupersededByOther;
            }
            if let Some(exp_profile) = expected.profile_name
                && !exp_profile.is_empty()
                && profile_name != exp_profile
            {
                return WindowsAssociationMatch::SupersededByOther;
            }
            if let Some(exp_ssid) = expected.ssid
                && !exp_ssid.is_empty()
                && ssid != exp_ssid
            {
                return WindowsAssociationMatch::SupersededByOther;
            }
            if let (Some(exp_bssid), Some(live_bssid)) = (expected.bssid, bssid.as_deref())
                && !exp_bssid.is_empty()
                && !live_bssid.is_empty()
                && !live_bssid.eq_ignore_ascii_case(exp_bssid)
            {
                return WindowsAssociationMatch::SupersededByOther;
            }
            WindowsAssociationMatch::MatchesAgent
        }
    }
}

/// Injectable OS operations for Windows disconnect and startup recovery paths.
pub trait WindowsNicOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot>;
    fn query_current_association(&self, canonical_nic: &str) -> WindowsLiveAssociation;
    fn disconnect_wlan(&self, canonical_nic: &str) -> WifiResult<()>;
    fn delete_default_routes(&self, if_index: u32);
    fn restore_ip(
        &self,
        if_index: u32,
        canonical_nic: &str,
        settings: &WindowsIpInterfaceSnapshot,
    ) -> WindowsRestoreOpOutcome;
    fn restore_dns(
        &self,
        canonical_nic: &str,
        settings: &WindowsDnsSnapshot,
    ) -> WindowsRestoreOpOutcome;
}

fn format_corrupt_restore_error(loaded: &WindowsRestoreLoadOutcome) -> String {
    if let Some(reason) = &loaded.newly_quarantined_reason {
        format!(
            "无线网卡恢复快照已损坏并隔离备份，无法确认副网卡原配置已恢复（{reason}，保留备份 {} 份）",
            loaded.quarantined_corrupt_files.len()
        )
    } else {
        format!(
            "存在 {} 份已隔离的损坏无线网卡恢复快照备份，无法确认副网卡原配置已恢复",
            loaded.quarantined_corrupt_files.len()
        )
    }
}

/// Executes guarded disconnect & restoration for one Windows NIC.
///
/// Checks `permit.check()` immediately before every OS write, verifies the NIC's live current
/// association from Windows WLAN APIs before mutating anything, preserves interface-level restore
/// records as pending (with zero NIC writes) when another/user connection took over, reports
/// unfinished errors when `wifi_nic_restore.json` is corrupt/quarantined, and fails closed without
/// deleting `wifi_nic_restore.json` whenever protection evidence or association proof is absent.
#[allow(clippy::too_many_arguments)]
pub fn execute_guarded_disconnect(
    canonical_nic: &str,
    known_if_index: Option<u32>,
    is_agent_managed: bool,
    in_flight_rollback: bool,
    expected_association: WindowsExpectedAssociation<'_>,
    explicit_hint: Option<&UplinkHint>,
    hint_cache: &UplinkHintCache,
    restore_store: &WindowsNicRestoreStore,
    permit: &dyn WifiWritePermit,
    ops: &dyn WindowsNicOps,
) -> WifiResult<WifiDisconnectOutcome> {
    permit.check()?;
    let canonical = canonical_nic_key(canonical_nic);
    let hint = hint_cache.effective(explicit_hint);
    let snap = match ops.snapshot_uplink(&hint) {
        Ok(snap) => snap,
        Err(err) => {
            agent_warn!(
                "wifi",
                "获取主上行保护快照失败，已拒绝断开并保留恢复记录 nic={canonical} reason={err}"
            );
            return Err(err);
        }
    };
    if snap.is_nic_protected(
        &canonical,
        known_if_index,
        in_flight_rollback || is_agent_managed,
    ) {
        return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
    }

    let loaded = restore_store
        .load_with_corrupt_status()
        .map_err(|err| WifiError::Io(format!("读取无线网卡恢复快照失败：{err}")))?;
    let entry = loaded.file.entries.get(&canonical).cloned();
    let corrupt_err = loaded
        .has_corrupt_restore_evidence()
        .then(|| format_corrupt_restore_error(&loaded));
    let fallback_if = known_if_index.or_else(|| entry.as_ref().and_then(|e| e.if_index));

    if !snap.has_primary_uplink_protection() {
        return Err(WifiError::PermissionDenied(
            "无法确定主上行网卡，禁止断开无线网卡".into(),
        ));
    }

    // Verify live OS association BEFORE any write so a secondary NIC taken over by a user network
    // is never disconnected or mutated (even if the user network installed a secondary default route).
    let effective_expected = WindowsExpectedAssociation {
        profile_name: expected_association
            .profile_name
            .or_else(|| entry.as_ref().and_then(|e| e.profile_name.as_deref())),
        ssid: expected_association
            .ssid
            .or_else(|| entry.as_ref().and_then(|e| e.ssid.as_deref())),
        bssid: expected_association
            .bssid
            .or_else(|| entry.as_ref().and_then(|e| e.bssid.as_deref())),
    };
    let live_assoc = ops.query_current_association(&canonical);
    let assoc_match = classify_windows_live_association(&live_assoc, &effective_expected);
    match assoc_match {
        WindowsAssociationMatch::SupersededByOther => {
            if entry.is_some() {
                if let Err(err) =
                    restore_store.mark_superseded_pending_interface_restore(&canonical)
                {
                    agent_warn!(
                        "wifi",
                        "标记已被替换副网卡为接口待恢复失败 nic={canonical} reason={err}"
                    );
                    return Err(WifiError::Io(err.to_string()));
                }
                agent_warn!(
                    "wifi",
                    "副网卡当前无线关联已被其他连接接管，跳过全部网卡写操作并保留接口原配置待恢复 nic={canonical}"
                );
                return Ok(WifiDisconnectOutcome::SupersededInterfaceRestorePending);
            }
            if let Some(reason) = corrupt_err {
                agent_warn!(
                    "wifi",
                    "副网卡已被其他连接接管且恢复快照已损坏，跳过写操作并回报未完成 nic={canonical}"
                );
                return Err(WifiError::Io(reason));
            }
            agent_info!(
                "wifi",
                "副网卡当前关联已不是代理建立的连接且无待恢复接口记录，跳过写操作 nic={canonical}"
            );
            return Ok(WifiDisconnectOutcome::SupersededByOtherConnection);
        }
        WindowsAssociationMatch::Unverifiable => {
            agent_warn!(
                "wifi",
                "无法核实副网卡当前无线关联，拒绝写操作并保留恢复记录 nic={canonical} live={live_assoc:?}"
            );
            return Err(WifiError::PermissionDenied(
                "无法核实副网卡当前无线关联，已拒绝断开并保留恢复记录".into(),
            ));
        }
        WindowsAssociationMatch::MatchesAgent | WindowsAssociationMatch::AlreadyDisconnected => {}
    }

    if snap.has_any_v6_default_route_for(&canonical, fallback_if) {
        return Err(WifiError::PermissionDenied(
            "禁止断开承载默认路由的网卡".into(),
        ));
    }
    if snap.has_any_v4_default_route_for(&canonical, fallback_if) {
        let is_isolated_rollback = (in_flight_rollback || is_agent_managed)
            && snap
                .find_adapter(&canonical)
                .is_some_and(|a| a.ipv4_metric >= ISOLATED_INTERFACE_METRIC);
        if !is_isolated_rollback {
            return Err(WifiError::PermissionDenied(
                "禁止断开承载默认路由的网卡".into(),
            ));
        }
    }

    if !in_flight_rollback && !is_agent_managed && entry.is_none() {
        if let Some(reason) = corrupt_err {
            return Err(WifiError::Io(reason));
        }
        return Ok(WifiDisconnectOutcome::Cleaned);
    }

    let live_if_index = snap.resolve_safe_if_index(&canonical, known_if_index);
    if assoc_match == WindowsAssociationMatch::MatchesAgent {
        permit.check()?;
        ops.disconnect_wlan(&canonical)?;
        if let Some(if_idx) = live_if_index {
            permit.check()?;
            ops.delete_default_routes(if_idx);
        }
    }

    let Some(entry) = entry else {
        if let Some(reason) = corrupt_err {
            return Err(WifiError::Io(reason));
        }
        return Ok(WifiDisconnectOutcome::Cleaned);
    };

    let mut first_err: Option<WifiError> = None;
    let mut ip_missing = false;
    if let Some(if_idx) =
        live_if_index.or_else(|| snap.resolve_safe_if_index(&canonical, entry.if_index))
    {
        permit.check()?;
        match ops.restore_ip(if_idx, &canonical, &entry.ip_interface) {
            WindowsRestoreOpOutcome::Applied => {}
            WindowsRestoreOpOutcome::MissingInterface => ip_missing = true,
            WindowsRestoreOpOutcome::Failed(err) => first_err = Some(err),
        }
    }
    if let Some(dns) = &entry.dns {
        permit.check()?;
        if let WindowsRestoreOpOutcome::Failed(err) = ops.restore_dns(&canonical, dns)
            && first_err.is_none()
        {
            first_err = Some(err);
        }
    }

    if (first_err.is_none() || ip_missing)
        && let Err(err) = restore_store.remove(&canonical)
    {
        agent_warn!(
            "wifi",
            "删除无线网卡恢复快照条目失败 nic={canonical} reason={err}"
        );
        if first_err.is_none() {
            first_err = Some(WifiError::Io(err.to_string()));
        }
    }

    match first_err {
        Some(err) => Err(err),
        None => Ok(WifiDisconnectOutcome::Cleaned),
    }
}

/// Executes guarded startup/shutdown leftover state recovery on Windows.
///
/// Strictly fail-closed:
/// - Quarantines corrupt/truncated/unknown-version `wifi_nic_restore.json` backups WITHOUT
///   reporting `Ok(())`; any newly or previously quarantined corrupt backup causes recovery to
///   return `Err(WifiError::Io(_))` so uninstall preserves backups and diagnostics surface them.
/// - Excludes every NIC in `excluded_in_use_nics` (current run's active/in-flight leases), leaving
///   their live links and `wifi_nic_restore.json` entries completely untouched.
/// - Skips any NIC currently protecting the primary uplink (`SkipProtected`) and returns `Err` so
///   upper layers keep retry flags and restore files.
/// - Queries live OS association on each leftover NIC before mutating it: if superseded by a user
///   connection, performs zero NIC writes, keeps the persisted baseline marked as pending
///   interface restoration, and returns `Err(PermissionDenied)`; if unverifiable, performs zero
///   NIC writes, preserves the record, and returns `Err`.
pub fn execute_guarded_recover(
    excluded_in_use_nics: &HashSet<String>,
    hint_cache: &UplinkHintCache,
    restore_store: &WindowsNicRestoreStore,
    permit: &dyn WifiWritePermit,
    ops: &dyn WindowsNicOps,
) -> WifiResult<()> {
    permit.check()?;
    let loaded = restore_store
        .load_with_corrupt_status()
        .map_err(|err| WifiError::Io(format!("读取无线网卡恢复快照失败：{err}")))?;
    let corrupt_err = loaded
        .has_corrupt_restore_evidence()
        .then(|| format_corrupt_restore_error(&loaded));
    let entries: Vec<WindowsNicRestoreEntry> = loaded.file.entries.into_values().collect();
    let normalized_in_use: HashSet<String> = excluded_in_use_nics
        .iter()
        .map(|id| canonical_nic_key(id))
        .collect();
    if entries
        .iter()
        .all(|e| normalized_in_use.contains(&canonical_nic_key(&e.nic_id)))
    {
        if let Some(reason) = corrupt_err {
            return Err(WifiError::Io(reason));
        }
        return Ok(());
    }

    let hint = hint_cache.effective(None);
    let snap = ops.snapshot_uplink(&hint).inspect_err(|err| {
        agent_warn!(
            "wifi",
            "恢复阶段获取主上行保护快照失败，已中止恢复并保留快照文件 reason={err}"
        );
    })?;
    if !snap.has_primary_uplink_protection() {
        agent_warn!(
            "wifi",
            "恢复阶段缺少主上行保护证据，已中止恢复并保留快照文件"
        );
        return Err(WifiError::UplinkUnknown);
    }
    if let Err(err) = check_windows_uplink_gate(&snap) {
        agent_warn!(
            "wifi",
            "当前非已证实有线上行，恢复阶段拒绝执行网卡写操作并保留快照文件 reason={err}"
        );
        return Err(err);
    }

    let mut assoc_by_nic: HashMap<String, WindowsAssociationMatch> = HashMap::new();
    let mut skip_ids = snap.protected_ids.clone();

    for entry in &entries {
        let key = canonical_nic_key(&entry.nic_id);
        if normalized_in_use.contains(&key) {
            continue;
        }
        let already_primary = skip_ids.contains(&key)
            || entry
                .if_index
                .is_some_and(|idx| snap.protected_ifs.contains(&idx));
        if already_primary {
            continue;
        }
        let expected = WindowsExpectedAssociation {
            profile_name: entry.profile_name.as_deref(),
            ssid: entry.ssid.as_deref(),
            bssid: entry.bssid.as_deref(),
        };
        let live_assoc = ops.query_current_association(&key);
        let assoc_match = classify_windows_live_association(&live_assoc, &expected);
        assoc_by_nic.insert(key.clone(), assoc_match);

        // If the NIC still holds an agent/disconnected/unverifiable link AND carries any default
        // route, treat it as protected (zero writes, preserve record). If superseded by a user
        // connection, we perform ZERO NIC writes and keep the record marked as pending interface
        // restore below.
        if assoc_match != WindowsAssociationMatch::SupersededByOther
            && snap.has_any_default_route_for(&entry.nic_id, entry.if_index)
        {
            skip_ids.insert(key);
        }
    }

    let plan = build_restore_plan_excluding_in_use(
        &entries,
        &skip_ids,
        &snap.protected_ifs,
        &normalized_in_use,
        true,
    );
    let mut first_err: Option<WifiError> = None;
    let mut skipped_protected = false;
    let mut skipped_unverifiable = false;
    let mut skipped_superseded = false;
    let mut failed_nics: HashSet<String> = HashSet::new();

    for action in plan {
        match action {
            RestoreAction::SkipInUse { nic_id } => {
                agent_info!(
                    "wifi",
                    "残留恢复跳过本次运行正在使用的副网卡并保留其恢复记录 nic={nic_id}"
                );
            }
            RestoreAction::SkipProtected { nic_id } => {
                skipped_protected = true;
                agent_warn!("wifi", "恢复快照跳过当前主上行网卡 nic={nic_id}");
            }
            RestoreAction::DisconnectWlan { nic_id } => match assoc_by_nic.get(&nic_id).copied() {
                Some(WindowsAssociationMatch::MatchesAgent) => {
                    permit.check()?;
                    if let Err(err) = ops.disconnect_wlan(&nic_id) {
                        failed_nics.insert(nic_id);
                        if first_err.is_none() {
                            first_err = Some(err);
                        }
                    }
                }
                Some(WindowsAssociationMatch::AlreadyDisconnected) => {}
                Some(WindowsAssociationMatch::SupersededByOther) => {
                    skipped_superseded = true;
                    failed_nics.insert(nic_id.clone());
                    if let Err(err) =
                        restore_store.mark_superseded_pending_interface_restore(&nic_id)
                        && first_err.is_none()
                    {
                        first_err = Some(WifiError::Io(err.to_string()));
                    }
                    agent_warn!(
                        "wifi",
                        "残留恢复检测到副网卡已被其他连接接管，跳过全部写操作并保留接口原配置待恢复 nic={nic_id}"
                    );
                }
                Some(WindowsAssociationMatch::Unverifiable) | None => {
                    skipped_unverifiable = true;
                    failed_nics.insert(nic_id.clone());
                    agent_warn!(
                        "wifi",
                        "残留恢复无法核实副网卡当前关联，已跳过写操作并保留记录 nic={nic_id}"
                    );
                }
            },
            RestoreAction::RestoreIpInterface {
                nic_id,
                if_index,
                settings,
            } => {
                if failed_nics.contains(&nic_id)
                    || matches!(
                        assoc_by_nic.get(&nic_id).copied(),
                        Some(
                            WindowsAssociationMatch::SupersededByOther
                                | WindowsAssociationMatch::Unverifiable
                        ) | None
                    )
                {
                    continue;
                }
                if let Some(idx) = snap.resolve_safe_if_index(&nic_id, if_index) {
                    permit.check()?;
                    if let WindowsRestoreOpOutcome::Failed(err) =
                        ops.restore_ip(idx, &nic_id, &settings)
                    {
                        failed_nics.insert(nic_id);
                        if first_err.is_none() {
                            first_err = Some(err);
                        }
                    }
                }
            }
            RestoreAction::RestoreDns { nic_id, settings } => {
                if failed_nics.contains(&nic_id)
                    || matches!(
                        assoc_by_nic.get(&nic_id).copied(),
                        Some(
                            WindowsAssociationMatch::SupersededByOther
                                | WindowsAssociationMatch::Unverifiable
                        ) | None
                    )
                {
                    continue;
                }
                permit.check()?;
                if let WindowsRestoreOpOutcome::Failed(err) = ops.restore_dns(&nic_id, &settings) {
                    failed_nics.insert(nic_id);
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
            RestoreAction::RemoveSnapshotEntry { nic_id } => {
                if !failed_nics.contains(&nic_id)
                    && matches!(
                        assoc_by_nic.get(&nic_id).copied(),
                        Some(
                            WindowsAssociationMatch::MatchesAgent
                                | WindowsAssociationMatch::AlreadyDisconnected
                        )
                    )
                {
                    if let Err(err) = restore_store.remove(&nic_id) {
                        agent_warn!(
                            "wifi",
                            "清理无线网卡恢复快照条目失败 nic={nic_id} reason={err}"
                        );
                        if first_err.is_none() {
                            first_err = Some(WifiError::Io(err.to_string()));
                        }
                    } else {
                        agent_info!("wifi", "已恢复并清理副无线网卡隔离状态 nic={nic_id}");
                    }
                }
            }
        }
    }

    if let Some(err) = first_err {
        return Err(err);
    }
    if let Some(reason) = corrupt_err {
        return Err(WifiError::Io(reason));
    }
    let remaining_non_in_use: Vec<WindowsNicRestoreEntry> = restore_store
        .list_entries()
        .map_err(|err| WifiError::Io(format!("复核无线网卡恢复快照失败：{err}")))?
        .into_iter()
        .filter(|e| !normalized_in_use.contains(&canonical_nic_key(&e.nic_id)))
        .collect();
    if skipped_superseded && !skipped_protected && !skipped_unverifiable {
        return Err(WifiError::PermissionDenied(
            "副网卡当前被其他无线连接接管，接口原配置待恢复，已保留恢复记录".into(),
        ));
    }
    if skipped_protected || skipped_unverifiable || !remaining_non_in_use.is_empty() {
        return Err(WifiError::PermissionDenied(
            "仍有受主上行保护、无法核实或未清理的无线网卡恢复记录，已保留恢复文件待安全重试".into(),
        ));
    }
    Ok(())
}
