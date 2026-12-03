//! Guarded disconnect, revocation teardown, dirty-NIC retry, and idle reaping routines for
//! [`crate::wifi::pool::WifiConnectionPool`].

use super::{
    PoolWriteCap, WifiConnectionPool,
    guards::{CleanupTicket, SlotRevertGuard},
    state::{NicSlot, NicSlotPhase, PoolInner, WifiAcquirePurpose},
};
use crate::{
    agent_info, agent_warn,
    wifi::{
        PrimaryUplinkKind, WifiDisconnectOutcome, WifiError, WifiResult,
        permit::WifiPermitSnapshot,
        uplink::{assess_interfaces, strip_wifi_adapter_prefix},
    },
};
use lp_agent_proto::WifiDirectHostStatus;
use std::sync::Arc;
use tokio::time::{Instant, timeout};

impl PoolInner {
    /// Refreshes primary-uplink protection evidence via an ordered `inspect_host` call when the
    /// cached evidence has expired (for example before a 90 s sticky-idle timer or manual
    /// disconnect). Never fabricates protection evidence on failure/timeout.
    pub(super) async fn refresh_protection_evidence_if_stale(&self) {
        let now = Instant::now();
        let snap = self.permit.snapshot();
        if snap.has_fresh_protection_evidence && snap.is_fresh_at(now) {
            return;
        }
        if !self.backend.is_supported() {
            return;
        }
        let (ticket, uplink_hint, managed_nics, scan_restricted, scan_permission_denied) = {
            let st = self.state.lock().expect("wifi pool lock poisoned");
            let ticket = self.permit.begin_check(PoolWriteCap::mint());
            (
                ticket,
                st.uplink_hint.clone(),
                st.managed_nic_ids(),
                st.scan_restricted_by_location,
                st.scan_permission_denied,
            )
        };
        let inspect_timeout = self.permit.config().inspect_timeout;
        match timeout(
            inspect_timeout,
            self.backend.inspect_host(uplink_hint.clone()),
        )
        .await
        {
            Ok(Ok(snapshot)) => {
                let mut assessment = assess_interfaces(
                    true,
                    snapshot.primary_uplink,
                    snapshot.interfaces,
                    &uplink_hint,
                    &self.config.uplink_policy,
                    &managed_nics,
                    scan_restricted,
                );
                if !assessment.eligible_nic_ids.is_empty()
                    && !scan_restricted
                    && scan_permission_denied
                {
                    assessment.host_status = WifiDirectHostStatus::PermissionDenied;
                }
                let _ = self.permit.update_from_assessment_ordered(
                    ticket,
                    assessment,
                    Instant::now(),
                    PoolWriteCap::mint(),
                );
            }
            Ok(Err(err)) => {
                let _ = self.permit.revoke_on_error_ordered(
                    ticket,
                    err,
                    Instant::now(),
                    PoolWriteCap::mint(),
                );
            }
            Err(_) => {
                let _ = self.permit.revoke_on_error_ordered(
                    ticket,
                    WifiError::Timeout("检查主上行与无线网卡状态超时".into()),
                    Instant::now(),
                    PoolWriteCap::mint(),
                );
            }
        }
    }

    /// Executes a serialized, permit-gated OS disconnect for a slot owned by `ticket`.
    pub(super) async fn disconnect_slot_guarded(
        self: &Arc<Self>,
        ticket: CleanupTicket,
        emit_disconnect_event: bool,
    ) -> WifiResult<()> {
        let nic_id = ticket.nic_id().to_owned();
        let device_key = ticket.device_key().to_owned();
        let nic_lock = self.cleanup_lock_for(&nic_id);
        let _nic_guard = nic_lock.lock().await;

        let Some(record) = ticket.secondary_link_record().cloned() else {
            agent_warn!(
                "wifi",
                "缺少代理建立副连接的正向记录，拒绝断开并记为未清理 nic={}",
                nic_id
            );
            ticket.complete_dirty();
            return Err(WifiError::PermissionDenied(
                "缺少代理建立副连接的正向记录，拒绝断开网卡".into(),
            ));
        };

        let cleanup_permit = match self
            .permit
            .issue_cleanup_permit(record, PoolWriteCap::mint())
        {
            Ok(permit) => permit,
            Err(err) => {
                agent_warn!(
                    "wifi",
                    "缺少有效主上行保护证据或目标网卡受保护，跳过断开并记为未清理 nic={} reason={err}",
                    nic_id
                );
                ticket.complete_dirty();
                return Err(err);
            }
        };

        let (cancel_permit, mut cancel_guard) = cleanup_permit.with_cancel_on_drop();
        let res = self
            .backend
            .disconnect(&nic_id, &cancel_permit, PoolWriteCap::mint())
            .await;
        cancel_guard.defuse();

        match res {
            Ok(WifiDisconnectOutcome::Cleaned) => {
                ticket.complete_clean();
                if emit_disconnect_event {
                    self.notify_disconnected(&device_key);
                }
                Ok(())
            }
            Ok(WifiDisconnectOutcome::SupersededByOtherConnection) => {
                agent_info!(
                    "wifi",
                    "副网卡已被其他连接替换，未执行断开并结束代理记录 nic={}",
                    nic_id
                );
                ticket.complete_clean();
                if emit_disconnect_event {
                    self.notify_disconnected(&device_key);
                }
                Ok(())
            }
            Ok(WifiDisconnectOutcome::SupersededInterfaceRestorePending) => {
                agent_warn!(
                    "wifi",
                    "副网卡已被其他连接接管，未断开用户连接；接口原配置仍待恢复，已保留恢复记录 nic={}",
                    nic_id
                );
                self.recovery_pending
                    .store(true, std::sync::atomic::Ordering::Release);
                ticket.complete_dirty();
                if emit_disconnect_event {
                    self.notify_disconnected(&device_key);
                }
                Err(WifiError::PermissionDenied(
                    "副网卡已被其他无线连接接管，接口原配置待恢复".into(),
                ))
            }
            Err(err) => {
                agent_warn!(
                    "wifi",
                    "断开副网卡失败或被保护拒绝，已记为未清理等待安全重试 nic={} reason={err}",
                    nic_id
                );
                ticket.complete_dirty();
                Err(err)
            }
        }
    }

    /// Retries guarded cleanup for any `DirtyUncleaned` slots that are unprotected under fresh
    /// primary-uplink protection evidence.
    pub(super) async fn retry_dirty_cleanups(self: &Arc<Self>) -> Vec<String> {
        let now = Instant::now();
        let snap = self.permit.snapshot();
        if !snap.has_fresh_protection_evidence || !snap.is_fresh_at(now) {
            return Vec::new();
        }
        let tickets: Vec<CleanupTicket> = {
            let mut st = self.state.lock().expect("wifi pool lock poisoned");
            let mut out = Vec::new();
            let dirty_nics: Vec<String> = st
                .slots
                .iter()
                .filter(|(_, slot)| matches!(slot.phase, NicSlotPhase::DirtyUncleaned { .. }))
                .map(|(nic_id, _)| nic_id.clone())
                .collect();
            for nic_id in dirty_nics {
                if !snap.can_safely_cleanup_nic_at(&nic_id, now) {
                    continue;
                }
                let clean_gen = st.bump_gen();
                if let Some(slot) = st.slots.get_mut(&nic_id) {
                    let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
                    if let NicSlotPhase::DirtyUncleaned { device_key, ssid } = prev {
                        slot.generation = clean_gen;
                        slot.phase = NicSlotPhase::Cleaning {
                            device_key: device_key.clone(),
                            ssid: ssid.clone(),
                        };
                        out.push(CleanupTicket::new(
                            Arc::clone(self),
                            nic_id,
                            clean_gen,
                            device_key,
                            ssid,
                        ));
                    }
                }
            }
            out
        };

        let mut cleaned_keys = Vec::new();
        for ticket in tickets {
            let nic_id = ticket.nic_id().to_owned();
            let device_key = ticket.device_key().to_owned();
            if self.disconnect_slot_guarded(ticket, true).await.is_ok() {
                agent_info!("wifi", "未清理副网卡已安全重试断开 nic={}", nic_id);
                if !device_key.is_empty() {
                    cleaned_keys.push(device_key);
                }
            }
        }
        cleaned_keys
    }

    pub(super) async fn disconnect_if_sticky_gen(
        self: &Arc<Self>,
        nic_id: &str,
        expected_gen: u64,
    ) -> Option<String> {
        let still_due = {
            let st = self.state.lock().expect("wifi pool lock poisoned");
            st.slots.get(nic_id).is_some_and(|slot| {
                slot.generation == expected_gen
                    && matches!(
                        slot.phase,
                        NicSlotPhase::StickyIdle { expires_at, .. } if Instant::now() >= expires_at
                    )
            })
        };
        if !still_due {
            return None;
        }
        self.refresh_protection_evidence_if_stale().await;

        let ticket = {
            let mut st = self.state.lock().expect("wifi pool lock poisoned");
            let should_evict = st.slots.get(nic_id).is_some_and(|slot| {
                slot.generation == expected_gen
                    && matches!(
                        slot.phase,
                        NicSlotPhase::StickyIdle { expires_at, .. } if Instant::now() >= expires_at
                    )
            });
            if !should_evict {
                return None;
            }
            let clean_gen = st.bump_gen();
            let slot = st.slots.get_mut(nic_id).expect("checked");
            slot.generation = clean_gen;
            match std::mem::replace(&mut slot.phase, NicSlotPhase::Idle) {
                NicSlotPhase::StickyIdle {
                    device_key, lease, ..
                } => {
                    let ssid = lease.ssid;
                    slot.phase = NicSlotPhase::Cleaning {
                        device_key: device_key.clone(),
                        ssid: ssid.clone(),
                    };
                    Some(CleanupTicket::new(
                        Arc::clone(self),
                        nic_id.to_owned(),
                        clean_gen,
                        device_key,
                        ssid,
                    ))
                }
                _ => None,
            }
        }?;

        let key = ticket.device_key().to_owned();
        match self.disconnect_slot_guarded(ticket, true).await {
            Ok(()) => {
                agent_info!(
                    "wifi",
                    "空闲超时自动断开无线直连 nic={} device={}",
                    nic_id,
                    key
                );
                Some(key)
            }
            Err(_) => None,
        }
    }
}

impl WifiConnectionPool {
    /// Transitions an aborted/revoked `Connecting` slot into `Cleaning` under a [`CleanupTicket`]
    /// and executes the single guarded disconnect path.
    pub(super) async fn cleanup_aborted_connect(
        &self,
        nic_id: &str,
        expected_gen: u64,
        device_key: &str,
        ssid: &str,
        revert: &mut SlotRevertGuard,
    ) {
        let ticket = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let owned = st
                .slots
                .get(nic_id)
                .is_some_and(|slot| slot.generation == expected_gen);
            if !owned {
                None
            } else {
                let g = st.bump_gen();
                if let Some(slot) = st.slots.get_mut(nic_id) {
                    slot.generation = g;
                    slot.phase = NicSlotPhase::Cleaning {
                        device_key: device_key.to_owned(),
                        ssid: ssid.to_owned(),
                    };
                }
                Some(CleanupTicket::new(
                    Arc::clone(&self.inner),
                    nic_id.to_owned(),
                    g,
                    device_key.to_owned(),
                    ssid.to_owned(),
                ))
            }
        };
        revert.defuse();
        if let Some(ticket) = ticket {
            let _ = self.inner.disconnect_slot_guarded(ticket, false).await;
        }
    }

    /// Evicts any `ActiveBusy`/`StickyIdle`/`Connecting` slot whose NIC left `eligible_nic_ids`
    /// while the host stayed wired (for example that specific NIC became `UplinkProtected`).
    pub(super) async fn evict_ineligible_slots(
        &self,
        permit_snap: &WifiPermitSnapshot,
    ) -> Vec<String> {
        let now = Instant::now();
        let tickets: Vec<CleanupTicket> = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let mut entries = Vec::new();
            let candidate_nics: Vec<String> = st.slots.keys().cloned().collect();
            for nic_id in candidate_nics {
                if permit_snap.is_nic_eligible_at(&nic_id, now) {
                    continue;
                }
                let can_cleanup = permit_snap.can_safely_cleanup_nic_at(&nic_id, now);
                let action = st.slots.get(&nic_id).and_then(|slot| match &slot.phase {
                    NicSlotPhase::Connecting { .. } => Some((true, String::new(), String::new())),
                    NicSlotPhase::ActiveBusy {
                        device_key, lease, ..
                    }
                    | NicSlotPhase::StickyIdle {
                        device_key, lease, ..
                    } => Some((false, device_key.clone(), lease.ssid.clone())),
                    _ => None,
                });
                let Some((is_connecting, device_key, ssid)) = action else {
                    continue;
                };
                if is_connecting {
                    if let Some(NicSlot {
                        phase: NicSlotPhase::Connecting { revoked, .. },
                        ..
                    }) = st.slots.get_mut(&nic_id)
                    {
                        *revoked = true;
                    }
                    continue;
                }
                let new_gen = st.bump_gen();
                if let Some(slot) = st.slots.get_mut(&nic_id) {
                    slot.generation = new_gen;
                    if !can_cleanup {
                        slot.phase = NicSlotPhase::DirtyUncleaned { device_key, ssid };
                    } else {
                        slot.phase = NicSlotPhase::Cleaning {
                            device_key: device_key.clone(),
                            ssid: ssid.clone(),
                        };
                        entries.push(CleanupTicket::new(
                            Arc::clone(&self.inner),
                            nic_id,
                            new_gen,
                            device_key,
                            ssid,
                        ));
                    }
                }
            }
            entries
        };

        let mut disconnected = Vec::new();
        for ticket in tickets {
            let device_key = ticket.device_key().to_owned();
            if self
                .inner
                .disconnect_slot_guarded(ticket, true)
                .await
                .is_ok()
            {
                disconnected.push(device_key);
            }
        }
        disconnected
    }

    /// Tears down or marks `DirtyUncleaned` all agent-managed slots according to the already
    /// updated current permit snapshot (never disconnecting any NIC without fresh protection
    /// evidence).
    pub(super) async fn enforce_uplink_disabled_current(&self) -> Vec<String> {
        let now = Instant::now();
        let snap = self.inner.permit.snapshot();
        let tickets: Vec<CleanupTicket> = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let mut entries = Vec::new();
            let nics: Vec<String> = st.slots.keys().cloned().collect();
            for nic_id in nics {
                let can_cleanup = snap.can_safely_cleanup_nic_at(&nic_id, now);
                let kind = st.slots.get(&nic_id).map(|slot| match &slot.phase {
                    NicSlotPhase::Idle | NicSlotPhase::Cleaning { .. } => 0u8,
                    NicSlotPhase::Scanning => 1,
                    NicSlotPhase::Connecting { .. } => 2,
                    NicSlotPhase::ActiveBusy { .. } | NicSlotPhase::StickyIdle { .. } => 3,
                    NicSlotPhase::DirtyUncleaned { .. } => 4,
                });
                match kind {
                    Some(1) => {
                        let new_gen = st.bump_gen();
                        if let Some(slot) = st.slots.get_mut(&nic_id) {
                            slot.generation = new_gen;
                            slot.phase = NicSlotPhase::Idle;
                        }
                    }
                    Some(2) => {
                        if let Some(NicSlot {
                            phase: NicSlotPhase::Connecting { revoked, .. },
                            ..
                        }) = st.slots.get_mut(&nic_id)
                        {
                            *revoked = true;
                        }
                    }
                    Some(3) => {
                        let clean_gen = st.bump_gen();
                        if let Some(slot) = st.slots.get_mut(&nic_id) {
                            slot.generation = clean_gen;
                            let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
                            let (device_key, ssid) = match prev {
                                NicSlotPhase::ActiveBusy {
                                    device_key, lease, ..
                                }
                                | NicSlotPhase::StickyIdle {
                                    device_key, lease, ..
                                } => (device_key, lease.ssid),
                                _ => continue,
                            };
                            if can_cleanup {
                                slot.phase = NicSlotPhase::Cleaning {
                                    device_key: device_key.clone(),
                                    ssid: ssid.clone(),
                                };
                                entries.push(CleanupTicket::new(
                                    Arc::clone(&self.inner),
                                    nic_id,
                                    clean_gen,
                                    device_key,
                                    ssid,
                                ));
                            } else {
                                slot.phase = NicSlotPhase::DirtyUncleaned { device_key, ssid };
                            }
                        }
                    }
                    Some(4) if can_cleanup => {
                        let clean_gen = st.bump_gen();
                        if let Some(slot) = st.slots.get_mut(&nic_id) {
                            slot.generation = clean_gen;
                            let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
                            if let NicSlotPhase::DirtyUncleaned { device_key, ssid } = prev {
                                slot.phase = NicSlotPhase::Cleaning {
                                    device_key: device_key.clone(),
                                    ssid: ssid.clone(),
                                };
                                entries.push(CleanupTicket::new(
                                    Arc::clone(&self.inner),
                                    nic_id,
                                    clean_gen,
                                    device_key,
                                    ssid,
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
            entries
        };

        let mut disconnected_keys = Vec::new();
        for ticket in tickets {
            let nic_id = ticket.nic_id().to_owned();
            let device_key = ticket.device_key().to_owned();
            if self
                .inner
                .disconnect_slot_guarded(ticket, true)
                .await
                .is_ok()
            {
                agent_info!("wifi", "联网方式切换，已断开副网卡直连 nic={}", nic_id);
                if !device_key.is_empty() {
                    disconnected_keys.push(device_key);
                }
            }
        }
        disconnected_keys
    }

    /// Refreshes uplink protection evidence and immediately revokes/tears down agent-managed
    /// Wi-Fi Direct slots whenever uplink is disabled or forced closed.
    pub async fn enforce_uplink_disabled(&self) -> Vec<String> {
        match self.assess_host_with_teardown().await {
            Ok((assessment, disconnected))
                if assessment.primary_uplink != PrimaryUplinkKind::Wired =>
            {
                disconnected
            }
            Ok(_) => {
                let _ = self.inner.permit.revoke_now(
                    WifiError::WirelessUplinkDisabled,
                    true,
                    Instant::now(),
                    PoolWriteCap::mint(),
                );
                self.enforce_uplink_disabled_current().await
            }
            Err(_) => Vec::new(),
        }
    }

    /// Reaps any `StickyIdle` connections whose sticky deadline has elapsed.
    pub async fn reap_expired(&self) -> Vec<String> {
        let expired_candidates: Vec<(String, u64)> = {
            let now = Instant::now();
            let st = self.inner.state.lock().expect("wifi pool lock poisoned");
            st.slots
                .iter()
                .filter_map(|(nic_id, slot)| match slot.phase {
                    NicSlotPhase::StickyIdle { expires_at, .. } if now >= expires_at => {
                        Some((nic_id.clone(), slot.generation))
                    }
                    _ => None,
                })
                .collect()
        };

        let mut disconnected = Vec::new();
        for (nic_id, gen_id) in expired_candidates {
            if let Some(key) = self.inner.disconnect_if_sticky_gen(&nic_id, gen_id).await {
                disconnected.push(key);
            }
        }
        disconnected
    }

    /// Disconnects matching `StickyIdle` or `DirtyUncleaned` connection(s), refreshing stale
    /// protection evidence first so cleanup is always backed by fresh primary-uplink proof.
    pub async fn disconnect(
        &self,
        device_key: Option<&str>,
        adapter_id: Option<&str>,
    ) -> WifiResult<usize> {
        self.disconnect_internal(device_key, adapter_id, None).await
    }

    /// Disconnects matching `StickyIdle` or `DirtyUncleaned` connection(s) for `device_key` ONLY
    /// after verifying any matched slot's SSID equals `expected_ssid`.
    pub async fn disconnect_matching_ssid(
        &self,
        device_key: &str,
        adapter_id: Option<&str>,
        expected_ssid: &str,
    ) -> WifiResult<usize> {
        self.disconnect_internal(Some(device_key), adapter_id, Some(expected_ssid))
            .await
    }

    pub(super) async fn disconnect_internal(
        &self,
        device_key: Option<&str>,
        adapter_id: Option<&str>,
        expected_ssid: Option<&str>,
    ) -> WifiResult<usize> {
        self.inner.refresh_protection_evidence_if_stale().await;
        let target_nic = adapter_id.map(strip_wifi_adapter_prefix);
        let tickets: Vec<CleanupTicket> = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let mut matched = Vec::new();
            for (nic_id, slot) in &st.slots {
                if let Some(wanted_nic) = target_nic
                    && !nic_id.eq_ignore_ascii_case(wanted_nic)
                {
                    continue;
                }
                match &slot.phase {
                    NicSlotPhase::ActiveBusy {
                        device_key: dk,
                        lease,
                        purpose,
                        ..
                    } => {
                        if device_key.is_none_or(|w| w == dk) {
                            if let Some(want_ssid) = expected_ssid
                                && lease.ssid != want_ssid
                            {
                                return Err(WifiError::PermissionDenied(
                                    "无线网络名称与当前连接不一致".into(),
                                ));
                            }
                            return Err(match purpose {
                                WifiAcquirePurpose::PrintJob => WifiError::DeviceBusyPrinting,
                                _ => WifiError::NicBusy("该无线网卡正在执行操作".into()),
                            });
                        }
                    }
                    NicSlotPhase::Connecting {
                        device_key: dk,
                        ssid,
                        ..
                    }
                    | NicSlotPhase::Cleaning {
                        device_key: dk,
                        ssid,
                    } => {
                        if device_key.is_none_or(|w| w == dk) {
                            if let Some(want_ssid) = expected_ssid
                                && ssid != want_ssid
                            {
                                return Err(WifiError::PermissionDenied(
                                    "无线网络名称与当前连接不一致".into(),
                                ));
                            }
                            return Err(WifiError::NicBusy("该无线网卡正在连接或清理中".into()));
                        }
                    }
                    NicSlotPhase::StickyIdle {
                        device_key: dk,
                        lease,
                        ..
                    } => {
                        if device_key.is_none_or(|w| w == dk) {
                            if let Some(want_ssid) = expected_ssid
                                && lease.ssid != want_ssid
                            {
                                return Err(WifiError::PermissionDenied(
                                    "无线网络名称与当前连接不一致".into(),
                                ));
                            }
                            matched.push((nic_id.clone(), dk.clone(), lease.ssid.clone()));
                        }
                    }
                    NicSlotPhase::DirtyUncleaned {
                        device_key: dk,
                        ssid,
                    } => {
                        if device_key.is_none_or(|w| w == dk) {
                            if let Some(want_ssid) = expected_ssid
                                && ssid != want_ssid
                            {
                                return Err(WifiError::PermissionDenied(
                                    "无线网络名称与当前连接不一致".into(),
                                ));
                            }
                            matched.push((nic_id.clone(), dk.clone(), ssid.clone()));
                        }
                    }
                    NicSlotPhase::Idle | NicSlotPhase::Scanning => {}
                }
            }
            let mut planned = Vec::with_capacity(matched.len());
            for (nic_id, dk, ssid) in matched {
                let clean_gen = st.bump_gen();
                if let Some(slot) = st.slots.get_mut(&nic_id) {
                    slot.generation = clean_gen;
                    slot.phase = NicSlotPhase::Cleaning {
                        device_key: dk.clone(),
                        ssid: ssid.clone(),
                    };
                    planned.push(CleanupTicket::new(
                        Arc::clone(&self.inner),
                        nic_id,
                        clean_gen,
                        dk,
                        ssid,
                    ));
                }
            }
            planned
        };

        let mut count = 0usize;
        for ticket in tickets {
            self.inner.disconnect_slot_guarded(ticket, false).await?;
            count += 1;
        }
        Ok(count)
    }
}
