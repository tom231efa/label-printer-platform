//! Exclusive secondary-NIC lease acquisition (`acquire` / `acquire_on_nic`) for
//! [`crate::wifi::pool::WifiConnectionPool`].

use super::{
    PoolWriteCap, WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool, WifiLeaseGuard,
    guards::SlotRevertGuard,
    state::{NicSlot, NicSlotPhase, ReserveSlotOutcome},
};
use crate::{
    agent_warn,
    wifi::{
        WifiConnectRequest, WifiError, WifiLinkState, WifiResult,
        permit::host_status_to_blocking_error,
        secrets::resolve_passphrase,
        uplink::{SubnetConflictCheck, check_lease_conflict},
    },
};
use std::sync::Arc;
use tokio::time::{Instant, sleep_until};

impl WifiConnectionPool {
    /// Acquires exclusive access to an eligible secondary Wi-Fi NIC associated with
    /// `req.device_key` / `req.ssid`, returning a [`WifiLeaseGuard`] bound to the live permit.
    pub async fn acquire(&self, req: WifiAcquireRequest<'_>) -> WifiResult<WifiLeaseGuard> {
        self.acquire_internal(req, None).await
    }

    /// Acquires exclusive access pinned to a specific eligible secondary NIC (used by `wifi-diag`).
    pub async fn acquire_on_nic(
        &self,
        nic_id: &str,
        req: WifiAcquireRequest<'_>,
    ) -> WifiResult<WifiLeaseGuard> {
        self.acquire_internal(req, Some(nic_id)).await
    }

    async fn acquire_internal(
        &self,
        req: WifiAcquireRequest<'_>,
        target_nic: Option<&str>,
    ) -> WifiResult<WifiLeaseGuard> {
        let _initial_assessment = self.assess_host().await?;
        let now = Instant::now();
        let initial_permit = self.inner.permit.snapshot();
        if !initial_permit.is_active_at(now) {
            return Err(initial_permit.blocking_error_at(now));
        }

        let require_reassociate = req.explicit_passphrase.is_some();

        // 1. Check whether `device_key` is already tracked on a currently-eligible slot.
        let sticky_hit = self
            .inner
            .state
            .lock()
            .expect("wifi pool lock poisoned")
            .try_claim_existing_device(
                req.device_key,
                req.ssid,
                req.purpose,
                require_reassociate,
                target_nic,
                &initial_permit.eligible_nic_ids,
                &initial_permit.protected_nic_ids,
            )?;
        if let Some((nic_id, active_gen, _cached_lease)) = sticky_hit {
            let lease_permit = match self
                .inner
                .permit
                .issue_nic_handle(&nic_id, PoolWriteCap::mint())
            {
                Ok(p) => p,
                Err(err) => {
                    if let Some(ticket) = self
                        .inner
                        .release_active_slot(&nic_id, active_gen, true, true)
                    {
                        let _ = self.inner.disconnect_slot_guarded(ticket, true).await;
                    }
                    return Err(err);
                }
            };
            let live_ok = match lease_permit
                .run_guarded(self.inner.backend.query_status(&nic_id))
                .await
            {
                Ok(status)
                    if status.state == WifiLinkState::Connected
                        && status.lease.as_ref().is_some_and(|l| l.ssid == req.ssid) =>
                {
                    status.lease
                }
                Err(err) if lease_permit.is_revoked() => {
                    if let Some(ticket) = self
                        .inner
                        .release_active_slot(&nic_id, active_gen, true, true)
                    {
                        let _ = self.inner.disconnect_slot_guarded(ticket, true).await;
                    }
                    return Err(err);
                }
                _ => None,
            };
            if let Some(live_lease) = live_ok {
                lease_permit.check()?;
                return Ok(self.build_lease_guard(
                    nic_id,
                    active_gen,
                    req.device_key.to_owned(),
                    live_lease,
                    lease_permit,
                ));
            }
            if let Some(ticket) = self
                .inner
                .release_active_slot(&nic_id, active_gen, true, false)
            {
                let _ = self
                    .inner
                    .disconnect_slot_guarded(
                        ticket,
                        req.purpose == WifiAcquirePurpose::BackgroundPoll,
                    )
                    .await;
            }
            if req.purpose == WifiAcquirePurpose::BackgroundPoll {
                return Err(WifiError::NotConnected);
            }
        } else if req.purpose == WifiAcquirePurpose::BackgroundPoll {
            return Err(WifiError::NotConnected);
        }

        // 2. Resolve passphrase BEFORE touching any NIC or preempting another sticky printer.
        let (passphrase_owned, was_documented_default) =
            if let Some(explicit) = req.explicit_passphrase {
                (Some(explicit.clone()), false)
            } else {
                let resolved = resolve_passphrase(
                    req.device_key,
                    req.ssid,
                    req.catalog_rule,
                    req.security,
                    &self.inner.secrets,
                    &self.inner.auth_tracker,
                )?;
                let is_default = resolved.is_documented_default();
                (resolved.passphrase().cloned(), is_default)
            };

        let connect_timeout = req
            .connect_timeout
            .unwrap_or(self.inner.config.connect_timeout);
        let wait_deadline = Instant::now() + connect_timeout;

        // 3. Re-evaluate under fresh permit and reserve an eligible clean NIC.
        let (nic_id, connect_gen, uplink_hint, connect_permit) = loop {
            let assessment = self.assess_host().await?;
            if assessment.eligible_nic_ids.is_empty() {
                return Err(host_status_to_blocking_error(assessment.host_status));
            }
            let eligible_candidates: Vec<String> = if let Some(wanted) = target_nic {
                let list: Vec<String> = assessment
                    .eligible_nic_ids
                    .iter()
                    .filter(|nic| nic.eq_ignore_ascii_case(wanted))
                    .cloned()
                    .collect();
                if list.is_empty() {
                    return Err(WifiError::PermissionDenied(
                        "目标网卡当前不符合独立副网卡安全条件".into(),
                    ));
                }
                list
            } else {
                assessment.eligible_nic_ids
            };
            let general_permit = self
                .inner
                .permit
                .issue_general_handle(PoolWriteCap::mint())?;
            let notified = self.inner.slot_freed.notified();
            let reserve =
                self.inner
                    .reserve_nic_slot(&eligible_candidates, req.device_key, req.ssid)?;

            match reserve {
                ReserveSlotOutcome::WaitForCleanup => {
                    tokio::select! {
                        biased;
                        err = general_permit.wait_revoked() => return Err(err),
                        _ = sleep_until(wait_deadline) => {
                            return Err(WifiError::NicBusy("独立无线网卡仍在清理中".into()));
                        }
                        _ = notified => {}
                    }
                    continue;
                }
                ReserveSlotOutcome::Connecting {
                    nic_id,
                    gen_id,
                    uplink_hint,
                } => {
                    let permit = match self
                        .inner
                        .permit
                        .issue_nic_handle(&nic_id, PoolWriteCap::mint())
                    {
                        Ok(p) => p,
                        Err(err) => {
                            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
                            st.reset_slot_if_gen(&nic_id, gen_id);
                            drop(st);
                            self.inner.slot_freed.notify_waiters();
                            return Err(err);
                        }
                    };
                    break (nic_id, gen_id, uplink_hint, permit);
                }
                ReserveSlotOutcome::PreemptCleaning {
                    ticket,
                    emit_victim_disconnect,
                } => {
                    let nic = ticket.nic_id().to_owned();
                    let permit = self
                        .inner
                        .permit
                        .issue_nic_handle(&nic, PoolWriteCap::mint());
                    let disc_res = self
                        .inner
                        .disconnect_slot_guarded(ticket, emit_victim_disconnect)
                        .await;
                    disc_res?;
                    let permit = permit?;
                    permit.check()?;
                    continue;
                }
            }
        };

        let mut revert =
            SlotRevertGuard::new_connect(Arc::clone(&self.inner), nic_id.clone(), connect_gen);
        if let Err(err) = connect_permit.check() {
            {
                let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
                st.reset_slot_if_gen(&nic_id, connect_gen);
            }
            revert.defuse();
            self.inner.slot_freed.notify_waiters();
            return Err(err);
        }

        let (cancel_permit, mut cancel_guard) = connect_permit.with_cancel_on_drop();
        let connect_res = connect_permit
            .run_guarded(async {
                let res = self
                    .inner
                    .backend
                    .connect(
                        WifiConnectRequest {
                            nic_id: &nic_id,
                            ssid: req.ssid,
                            bssid: req.bssid,
                            security: req.security,
                            passphrase: passphrase_owned.as_ref(),
                            timeout: connect_timeout,
                            uplink_hint: &uplink_hint,
                        },
                        &cancel_permit,
                        PoolWriteCap::mint(),
                    )
                    .await;
                cancel_guard.defuse();
                res
            })
            .await;

        let lease = match connect_res {
            Ok(lease) => lease,
            Err(err) => {
                self.cleanup_aborted_connect(
                    &nic_id,
                    connect_gen,
                    req.device_key,
                    req.ssid,
                    &mut revert,
                )
                .await;
                if matches!(err, WifiError::AuthFailed(_)) && req.explicit_passphrase.is_none() {
                    self.inner
                        .auth_tracker
                        .record_auth_failed(req.device_key, was_documented_default);
                }
                return Err(err);
            }
        };

        // 4. Verify lease does not collide with primary uplink IPv4 address.
        match check_lease_conflict(&lease, &uplink_hint) {
            SubnetConflictCheck::Clear => {}
            SubnetConflictCheck::OverlappingSubnetWarning => {
                agent_warn!(
                    "wifi",
                    "副无线网卡网段与主上行重叠，依赖网卡绑定隔离流量 nic={} local_ip={}",
                    nic_id,
                    lease.local_ip
                );
            }
            SubnetConflictCheck::ExactLocalIpConflict => {
                self.cleanup_aborted_connect(
                    &nic_id,
                    connect_gen,
                    req.device_key,
                    req.ssid,
                    &mut revert,
                )
                .await;
                return Err(WifiError::SubnetConflict(format!(
                    "副网卡地址 {} 与主上行冲突，已中止连接",
                    lease.local_ip
                )));
            }
        }

        // 5. Verify both slot ownership (not revoked) and permit freshness before activating!
        let permit_err = connect_permit.check().err();
        let active_result: Result<u64, WifiError> = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let slot_ok = st.slots.get(&nic_id).is_some_and(|slot| {
                slot.generation == connect_gen
                    && matches!(slot.phase, NicSlotPhase::Connecting { revoked: false, .. })
            });
            if slot_ok && permit_err.is_none() {
                let new_gen = st.bump_gen();
                let base_cred_rev = st.credential_revision(req.device_key);
                let slot_cred_rev = if req.explicit_passphrase.is_some() {
                    base_cred_rev.wrapping_add(1).max(1)
                } else {
                    base_cred_rev
                };
                st.slots.insert(
                    nic_id.clone(),
                    NicSlot {
                        generation: new_gen,
                        phase: NicSlotPhase::ActiveBusy {
                            device_key: req.device_key.to_owned(),
                            lease: lease.clone(),
                            purpose: req.purpose,
                            preserved_sticky_expiry: None,
                            credential_revision: slot_cred_rev,
                        },
                    },
                );
                Ok(new_gen)
            } else {
                Err(permit_err.unwrap_or_else(|| {
                    WifiError::Disconnected("无线直连已因联网方式变化中止".into())
                }))
            }
        };

        let active_gen = match active_result {
            Ok(g) => g,
            Err(err) => {
                self.cleanup_aborted_connect(
                    &nic_id,
                    connect_gen,
                    req.device_key,
                    req.ssid,
                    &mut revert,
                )
                .await;
                return Err(err);
            }
        };

        if req.explicit_passphrase.is_none() {
            self.inner
                .auth_tracker
                .record_auth_succeeded(req.device_key);
        }
        revert.defuse();

        Ok(self.build_lease_guard(
            nic_id,
            active_gen,
            req.device_key.to_owned(),
            lease,
            connect_permit,
        ))
    }
}
