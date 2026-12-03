//! Serialized startup/setup crash recovery, graceful shutdown teardown, and pool slot diagnostics
//! for [`crate::wifi::pool::WifiConnectionPool`].

use super::{
    PoolSlotSummary, PoolWriteCap, WifiConnectionPool,
    guards::CleanupTicket,
    state::{NicSlot, NicSlotPhase},
};
use crate::{
    agent_warn,
    wifi::{WifiCleanupStatus, WifiError, WifiResult},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::Ordering},
};
use tokio::time::Instant;

impl WifiConnectionPool {
    /// Collects all NIC IDs currently in use by active/in-flight operations of this running pool
    /// so leftover crash recovery never disconnects or deletes restore records for live leases.
    fn collect_in_use_nics(&self) -> BTreeSet<String> {
        let st = self.inner.state.lock().expect("wifi pool lock poisoned");
        st.slots
            .iter()
            .filter_map(|(nic_id, slot)| match &slot.phase {
                NicSlotPhase::Scanning
                | NicSlotPhase::Connecting { .. }
                | NicSlotPhase::ActiveBusy { .. }
                | NicSlotPhase::StickyIdle { .. }
                | NicSlotPhase::Cleaning { .. } => Some(nic_id.clone()),
                NicSlotPhase::Idle | NicSlotPhase::DirtyUncleaned { .. } => None,
            })
            .collect()
    }

    /// Serialized, permit-gated startup/setup crash recovery returning explicit
    /// [`WifiCleanupStatus`] (`Cleaned` / `PendingCleanup` / `Failed`).
    pub async fn recover_on_startup_status(&self) -> WifiCleanupStatus {
        if !self.inner.backend.is_supported() {
            self.inner.recovery_pending.store(false, Ordering::Release);
            return WifiCleanupStatus::Cleaned;
        }
        self.try_recover_leftover_state_status().await
    }

    /// Serialized, permit-gated startup/setup crash recovery: shares `recovery_lock` and
    /// `recovery_pending` with the periodic uplink monitor so startup and monitor never enter
    /// `backend.recover_leftover_state()` concurrently or repeat an already-completed recovery.
    pub async fn recover_on_startup(&self) -> WifiResult<()> {
        self.recover_on_startup_status().await.into_result()
    }

    /// Attempts leftover crash recovery only when fresh protection evidence proves wired uplink,
    /// returning explicit [`WifiCleanupStatus`] so unfinished/deferred recovery is never reported
    /// as cleaned.
    pub async fn try_recover_leftover_state_status(&self) -> WifiCleanupStatus {
        if !self.inner.backend.is_supported() {
            self.inner.recovery_pending.store(false, Ordering::Release);
            return WifiCleanupStatus::Cleaned;
        }
        let _recovery_guard = self.inner.recovery_lock.lock().await;
        if !self.inner.recovery_pending.load(Ordering::Acquire) {
            return WifiCleanupStatus::Cleaned;
        }
        if let Err(err) = self.assess_host().await {
            agent_warn!(
                "wifi",
                "残留恢复前评估主上行失败，保留待清理状态 reason={err}"
            );
            return WifiCleanupStatus::from_error(&err);
        }
        let in_use_nics = self.collect_in_use_nics();
        let recovery_permit = match self
            .inner
            .permit
            .issue_recovery_permit(in_use_nics, PoolWriteCap::mint())
        {
            Ok(permit) => permit,
            Err(err) => {
                let snap = self.inner.permit.snapshot();
                agent_warn!(
                    "wifi",
                    "当前无法证明有线上行，推迟残留无线隔离恢复并保留恢复记录 status={:?} uplink={:?}",
                    snap.host_status,
                    snap.primary_uplink
                );
                return WifiCleanupStatus::from_error(&err);
            }
        };
        let (cancel_permit, mut cancel_guard) = recovery_permit.with_cancel_on_drop();
        let res = self
            .inner
            .backend
            .recover_leftover_state(&cancel_permit, PoolWriteCap::mint())
            .await;
        cancel_guard.defuse();

        match res {
            Ok(()) => {
                self.inner.recovery_pending.store(false, Ordering::Release);
                WifiCleanupStatus::Cleaned
            }
            Err(err) => {
                agent_warn!("wifi", "残留无线隔离恢复未完成，保留重试标记 reason={err}");
                WifiCleanupStatus::from_error(&err)
            }
        }
    }

    /// Attempts leftover crash recovery only when fresh protection evidence proves wired uplink.
    ///
    /// Serialized via `recovery_lock`; clears `recovery_pending` ONLY when the backend confirms
    /// zero skipped or failed recovery records.
    pub async fn try_recover_leftover_state(&self) -> WifiResult<()> {
        self.try_recover_leftover_state_status().await.into_result()
    }

    /// Periodic maintenance tick executed by [`crate::wifi::monitor::WifiUplinkMonitor`].
    pub async fn refresh_permit_and_maintain(&self) {
        let _ = self.assess_host().await;
        if self.inner.recovery_pending.load(Ordering::Acquire) {
            let now = Instant::now();
            if self
                .inner
                .permit
                .snapshot()
                .can_safely_recover_leftover_at(now)
            {
                let _ = self.try_recover_leftover_state_status().await;
            }
        }
        let _ = self.reap_expired().await;
    }

    /// Immediately retries guarded disconnect for any `DirtyUncleaned` slots that can be cleaned
    /// safely under the current protection evidence.
    pub(crate) async fn retry_dirty_cleanups_now(&self) -> Vec<String> {
        self.inner.retry_dirty_cleanups().await
    }

    /// Force-disconnects every NIC tracked by this pool on graceful shutdown or remote uninstall,
    /// returning explicit [`WifiCleanupStatus`] (`Cleaned`, `PendingCleanup`, or `Failed`) so
    /// deferred/unfinished cleanup is NEVER misreported as cleaned.
    pub async fn disconnect_all_and_restore_status(&self) -> WifiCleanupStatus {
        if !self.inner.backend.is_supported() {
            self.inner.recovery_pending.store(false, Ordering::Release);
            return WifiCleanupStatus::Cleaned;
        }

        let (tickets, in_flight_cleaning): (Vec<CleanupTicket>, Vec<String>) = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let mut entries = Vec::new();
            let mut waiting = Vec::new();
            let nics: Vec<String> = st.slots.keys().cloned().collect();
            for nic_id in nics {
                let phase_action = st.slots.get(&nic_id).map(|slot| match &slot.phase {
                    NicSlotPhase::Idle => 0u8,
                    NicSlotPhase::Scanning => 1,
                    NicSlotPhase::Cleaning { .. } => 2,
                    NicSlotPhase::Connecting { .. }
                    | NicSlotPhase::DirtyUncleaned { .. }
                    | NicSlotPhase::ActiveBusy { .. }
                    | NicSlotPhase::StickyIdle { .. } => 3,
                });
                match phase_action {
                    Some(1) => {
                        let clean_gen = st.bump_gen();
                        if let Some(slot) = st.slots.get_mut(&nic_id) {
                            slot.generation = clean_gen;
                            slot.phase = NicSlotPhase::Idle;
                        }
                    }
                    Some(2) => {
                        waiting.push(nic_id);
                    }
                    Some(3) => {
                        let clean_gen = st.bump_gen();
                        if let Some(slot) = st.slots.get_mut(&nic_id) {
                            let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
                            let (dk, s) = match prev {
                                NicSlotPhase::Connecting {
                                    device_key, ssid, ..
                                }
                                | NicSlotPhase::DirtyUncleaned { device_key, ssid } => {
                                    (device_key, ssid)
                                }
                                NicSlotPhase::ActiveBusy {
                                    device_key, lease, ..
                                }
                                | NicSlotPhase::StickyIdle {
                                    device_key, lease, ..
                                } => (device_key, lease.ssid),
                                _ => continue,
                            };
                            slot.generation = clean_gen;
                            slot.phase = NicSlotPhase::Cleaning {
                                device_key: dk.clone(),
                                ssid: s.clone(),
                            };
                            entries.push(CleanupTicket::new(
                                Arc::clone(&self.inner),
                                nic_id,
                                clean_gen,
                                dk,
                                s,
                            ));
                        }
                    }
                    _ => {}
                }
            }
            (entries, waiting)
        };

        let mut first_slot_err: Option<WifiError> = None;
        for ticket in tickets {
            if let Err(err) = self.inner.disconnect_slot_guarded(ticket, false).await
                && first_slot_err.is_none()
            {
                first_slot_err = Some(err);
            }
        }
        // Wait for any already-running per-NIC cleanup owner to finish, then retry if DirtyUncleaned.
        for nic_id in in_flight_cleaning {
            let lock = self.inner.cleanup_lock_for(&nic_id);
            let _guard = lock.lock().await;
            drop(_guard);
            let retry_ticket = {
                let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
                if matches!(
                    st.slots.get(&nic_id),
                    Some(NicSlot {
                        phase: NicSlotPhase::DirtyUncleaned { .. },
                        ..
                    })
                ) {
                    let clean_gen = st.bump_gen();
                    let slot = st.slots.get_mut(&nic_id).expect("checked");
                    let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
                    if let NicSlotPhase::DirtyUncleaned { device_key, ssid } = prev {
                        slot.generation = clean_gen;
                        slot.phase = NicSlotPhase::Cleaning {
                            device_key: device_key.clone(),
                            ssid: ssid.clone(),
                        };
                        Some(CleanupTicket::new(
                            Arc::clone(&self.inner),
                            nic_id,
                            clean_gen,
                            device_key,
                            ssid,
                        ))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(ticket) = retry_ticket
                && let Err(err) = self.inner.disconnect_slot_guarded(ticket, false).await
                && first_slot_err.is_none()
            {
                first_slot_err = Some(err);
            }
        }

        let has_uncleaned_slots = {
            let st = self.inner.state.lock().expect("wifi pool lock poisoned");
            st.slots
                .values()
                .any(|slot| !matches!(slot.phase, NicSlotPhase::Idle | NicSlotPhase::Scanning))
        };

        let _recovery_guard = self.inner.recovery_lock.lock().await;
        let pending_leftover = self.inner.recovery_pending.load(Ordering::Acquire);
        let in_use_nics = self.collect_in_use_nics();
        let recovery_err = match self
            .inner
            .permit
            .issue_recovery_permit(in_use_nics, PoolWriteCap::mint())
        {
            Ok(recovery_permit) => {
                let (cancel_permit, mut cancel_guard) = recovery_permit.with_cancel_on_drop();
                let res = self
                    .inner
                    .backend
                    .recover_leftover_state(&cancel_permit, PoolWriteCap::mint())
                    .await;
                cancel_guard.defuse();
                match res {
                    Ok(()) => {
                        self.inner.recovery_pending.store(false, Ordering::Release);
                        None
                    }
                    Err(err) => Some(err),
                }
            }
            Err(permit_err) => {
                if has_uncleaned_slots || first_slot_err.is_some() || pending_leftover {
                    Some(permit_err)
                } else {
                    None
                }
            }
        };

        if let Some(err) = first_slot_err {
            return WifiCleanupStatus::from_error(&err);
        }
        if let Some(err) = recovery_err {
            return WifiCleanupStatus::from_error(&err);
        }
        if has_uncleaned_slots {
            return WifiCleanupStatus::PendingCleanup {
                reason: "仍有未清理的副无线网卡连接，保留待安全重试".into(),
            };
        }
        WifiCleanupStatus::Cleaned
    }

    /// Force-disconnects every NIC tracked by this pool on graceful shutdown or remote uninstall,
    /// returning `Ok(())` ONLY when [`Self::disconnect_all_and_restore_status`] reports `Cleaned`.
    pub async fn disconnect_all_and_restore(&self) -> WifiResult<()> {
        self.disconnect_all_and_restore_status().await.into_result()
    }

    /// Returns `true` when `device_key` currently has an active or sticky-idle association.
    pub fn is_device_connected(&self, device_key: &str) -> bool {
        self.connected_nic_for_device(device_key).is_some()
    }

    /// Returns the `nic_id` currently holding an active or sticky-idle association for `device_key`.
    pub fn connected_nic_for_device(&self, device_key: &str) -> Option<String> {
        let st = self.inner.state.lock().expect("wifi pool lock poisoned");
        st.slots
            .iter()
            .find_map(|(nic_id, slot)| match &slot.phase {
                NicSlotPhase::ActiveBusy { device_key: dk, .. }
                | NicSlotPhase::StickyIdle { device_key: dk, .. }
                    if dk == device_key =>
                {
                    Some(nic_id.clone())
                }
                _ => None,
            })
    }

    /// Returns diagnostic snapshots of all NIC slots currently tracked by the pool.
    pub fn slot_summaries(&self) -> BTreeMap<String, PoolSlotSummary> {
        let st = self.inner.state.lock().expect("wifi pool lock poisoned");
        st.slots
            .iter()
            .map(|(nic_id, slot)| {
                let summary = match &slot.phase {
                    NicSlotPhase::Idle => PoolSlotSummary::Idle,
                    NicSlotPhase::Scanning => PoolSlotSummary::Scanning,
                    NicSlotPhase::Connecting {
                        device_key, ssid, ..
                    } => PoolSlotSummary::Connecting {
                        device_key: device_key.clone(),
                        ssid: ssid.clone(),
                    },
                    NicSlotPhase::ActiveBusy {
                        device_key,
                        lease,
                        purpose,
                        ..
                    } => PoolSlotSummary::ActiveBusy {
                        device_key: device_key.clone(),
                        ssid: lease.ssid.clone(),
                        purpose: *purpose,
                    },
                    NicSlotPhase::StickyIdle {
                        device_key, lease, ..
                    } => PoolSlotSummary::StickyIdle {
                        device_key: device_key.clone(),
                        ssid: lease.ssid.clone(),
                    },
                    NicSlotPhase::Cleaning { device_key, ssid } => PoolSlotSummary::Cleaning {
                        device_key: device_key.clone(),
                        ssid: ssid.clone(),
                    },
                    NicSlotPhase::DirtyUncleaned { device_key, ssid } => {
                        PoolSlotSummary::DirtyUncleaned {
                            device_key: device_key.clone(),
                            ssid: ssid.clone(),
                        }
                    }
                };
                (nic_id.clone(), summary)
            })
            .collect()
    }
}
