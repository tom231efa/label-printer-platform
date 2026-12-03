//! Multi-NIC Wi-Fi Direct connection pool with a single revocable permit authority, per-adapter
//! exclusive slots, serialized cleanup (`CleanupTicket` + per-NIC cleanup lock), sticky keep-alive
//! reuse, automatic idle disconnect, LRU preemption, credential integration, and serialized
//! permit-gated crash-recovery hooks.

#[path = "pool_acquire.rs"]
mod acquire;
#[path = "pool_cleanup.rs"]
mod cleanup;
#[path = "pool_guards.rs"]
mod guards;
#[path = "pool_recovery.rs"]
mod recovery;
#[path = "pool_state.rs"]
mod state;

pub use guards::WifiLeaseGuard;
pub use state::{PoolSlotSummary, WifiAcquirePurpose, WifiAcquireRequest, WifiScanOutcome};

use guards::SlotRevertGuard;
use state::{NicSlot, NicSlotPhase, PoolInner, PoolState};

use crate::wifi::{
    PrimaryUplinkKind, UplinkHint, WifiDirectBackend, WifiError, WifiLease, WifiResult,
    permit::{
        PermitApplyOutcome, PermitCheckTicket, WifiPermitAuthority, WifiPermitConfig,
        WifiPermitLease, WifiPermitSnapshot, host_status_to_blocking_error,
    },
    secrets::{WifiAuthTracker, WifiSecretStore, compute_credential_state},
    uplink::{WifiDirectConfig, WifiHostAssessment, assess_interfaces},
};
use anyhow::Result;
use lp_agent_proto::{
    CatalogWifiDirectRule, SecretPassphrase, WifiCredentialState, WifiDirectHostStatus,
    WifiSecurityKind,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};
use tokio::{
    sync::{Notify, broadcast, watch},
    time::{Instant, timeout},
};

/// Zero-sized capability token proving that a backend NIC write or permit-authority minting call
/// originated inside [`crate::wifi::pool`].
///
/// The private `()` field makes it a compile-time error for any code outside `crate::wifi::pool`
/// to construct `PoolWriteCap` or invoke [`WifiDirectBackend::scan`],
/// [`WifiDirectBackend::connect`], [`WifiDirectBackend::disconnect`], or
/// [`WifiDirectBackend::recover_leftover_state`] directly.
#[derive(Debug, Clone, Copy)]
pub struct PoolWriteCap(());

impl PoolWriteCap {
    const fn mint() -> Self {
        Self(())
    }
}

/// Manages one or more dedicated secondary Wi-Fi adapters under a single revocable permit.
#[derive(Clone)]
pub struct WifiConnectionPool {
    inner: Arc<PoolInner>,
}

impl WifiConnectionPool {
    /// Creates a new Wi-Fi Direct connection pool using `backend`, `secrets`, `config`, and an
    /// initial [`UplinkHint`].
    pub fn new(
        backend: Arc<dyn WifiDirectBackend>,
        secrets: Arc<WifiSecretStore>,
        config: WifiDirectConfig,
        uplink_hint: UplinkHint,
    ) -> Self {
        let supported = backend.is_supported();
        let (disconnect_tx, _) = broadcast::channel(64);
        let permit = WifiPermitAuthority::new(WifiPermitConfig::default(), PoolWriteCap::mint());
        if !supported {
            let _ = permit.mark_unsupported(Instant::now(), PoolWriteCap::mint());
        }
        Self {
            inner: Arc::new(PoolInner {
                backend,
                secrets,
                auth_tracker: WifiAuthTracker::new(),
                config,
                permit,
                recovery_pending: AtomicBool::new(supported),
                recovery_lock: tokio::sync::Mutex::new(()),
                cleanup_locks: Mutex::new(BTreeMap::new()),
                state: Mutex::new(PoolState {
                    uplink_hint,
                    scan_restricted_by_location: false,
                    scan_permission_denied: false,
                    slots: BTreeMap::new(),
                    credential_revisions: HashMap::new(),
                    next_gen: 0,
                }),
                disconnect_tx,
                slot_freed: Notify::new(),
            }),
        }
    }

    /// Subscribes to asynchronous disconnect notifications emitted only after a secondary NIC
    /// disconnect/restore actually completes.
    pub fn subscribe_disconnects(&self) -> broadcast::Receiver<String> {
        self.inner.disconnect_tx.subscribe()
    }

    /// Subscribes to authoritative permit state changes (used by the WS session loop).
    pub fn subscribe_permit(&self) -> watch::Receiver<WifiPermitSnapshot> {
        self.inner.permit.subscribe()
    }

    /// Returns the current authoritative permit snapshot.
    pub fn permit_snapshot(&self) -> WifiPermitSnapshot {
        self.inner.permit.snapshot()
    }

    /// Returns the live authoritative platform peer epoch counter (test helper for state-machine
    /// invariant verification).
    #[cfg(test)]
    pub(crate) fn current_peer_epoch(&self) -> u64 {
        self.inner.permit.current_peer_epoch()
    }

    /// Issues a revocable general [`WifiPermitLease`] bound to the current permit generation.
    pub fn issue_general_permit(&self) -> WifiResult<WifiPermitLease> {
        self.inner.permit.issue_general_handle(PoolWriteCap::mint())
    }

    /// Updates permit check interval, evidence TTL, and inspect timeout.
    pub fn set_permit_config(&self, config: WifiPermitConfig) {
        self.inner.permit.set_config(config);
    }

    /// Verifies that `generation` (and optional `nic_id`) is still active, fresh, same-peer-epoch,
    /// and unrevoked.
    pub fn verify_permit_generation(
        &self,
        generation: u64,
        nic_id: Option<&str>,
    ) -> WifiResult<()> {
        let now = Instant::now();
        let live_epoch = self.inner.permit.current_peer_epoch();
        let snap = self.inner.permit.snapshot();
        if !snap.matches_peer_epoch(live_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if !snap.is_active_at(now) {
            return Err(snap.blocking_error_at(now));
        }
        if snap.generation != generation {
            return Err(snap
                .revoked_reason
                .clone()
                .unwrap_or_else(|| WifiError::Disconnected("无线直连许可已撤销或已更新".into())));
        }
        if let Some(nic) = nic_id {
            if snap.is_nic_protected(nic) {
                return Err(WifiError::PermissionDenied(
                    "无线网卡已变为受保护上行网卡".into(),
                ));
            }
            if !snap.is_nic_eligible_at(nic, now) {
                return Err(WifiError::NoDedicatedNic);
            }
        }
        Ok(())
    }

    /// Returns a reference to the underlying [`WifiSecretStore`].
    pub fn secrets(&self) -> &Arc<WifiSecretStore> {
        &self.inner.secrets
    }

    /// Returns the active [`WifiDirectConfig`].
    pub fn config(&self) -> &WifiDirectConfig {
        &self.inner.config
    }

    /// Updates the live primary uplink hint, advancing the permit peer epoch and immediately
    /// invalidating existing permits whenever the routing/peer premise changes (ignoring purely
    /// ephemeral client TCP source-port changes across reconnects to the same server/interface).
    pub fn set_uplink_hint(&self, hint: UplinkHint) {
        let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
        let routing_changed = !st.uplink_hint.same_routing_premise(&hint);
        if st.uplink_hint != hint {
            st.uplink_hint = hint;
            if routing_changed {
                let _ = self
                    .inner
                    .permit
                    .on_uplink_hint_changed(PoolWriteCap::mint());
            }
        }
    }

    /// Returns a clone of the current [`UplinkHint`].
    pub fn uplink_hint(&self) -> UplinkHint {
        self.inner
            .state
            .lock()
            .expect("wifi pool lock poisoned")
            .uplink_hint
            .clone()
    }

    /// Computes the current [`WifiCredentialState`] for one device.
    pub fn credential_state(
        &self,
        device_key: &str,
        ssid: &str,
        rule: Option<&CatalogWifiDirectRule>,
        security: WifiSecurityKind,
    ) -> WifiCredentialState {
        compute_credential_state(
            device_key,
            ssid,
            rule,
            security,
            &self.inner.secrets,
            &self.inner.auth_tracker,
        )
    }

    /// Returns the monotonic credential revision counter for `device_key` (bumped whenever its
    /// saved passphrase is updated or cleared).
    pub fn credential_revision(&self, device_key: &str) -> u64 {
        self.inner
            .state
            .lock()
            .expect("wifi pool lock poisoned")
            .credential_revision(device_key)
    }

    /// Returns the SSID currently associated with `device_key` on any active, sticky, connecting,
    /// cleaning, or dirty slot in the pool.
    pub fn tracked_slot_ssid(&self, device_key: &str) -> Option<String> {
        self.inner
            .state
            .lock()
            .expect("wifi pool lock poisoned")
            .tracked_slot_ssid(device_key)
    }

    /// Saves an administrator-supplied passphrase locally and resets any prior configured-auth
    /// failure state for `device_key`.
    pub fn set_credential(
        &self,
        device_key: &str,
        ssid: &str,
        passphrase: SecretPassphrase,
    ) -> Result<()> {
        self.inner.secrets.set(device_key, ssid, passphrase)?;
        self.inner.auth_tracker.on_credential_set(device_key);
        self.inner
            .state
            .lock()
            .expect("wifi pool lock poisoned")
            .bump_credential_revision(device_key);
        Ok(())
    }

    /// Records in-memory auth-tracker and credential-revision state after an atomic setup/identity
    /// commit has persisted a new passphrase for `device_key`.
    pub(crate) fn note_credential_committed(&self, device_key: &str) {
        self.inner.auth_tracker.on_credential_set(device_key);
        self.inner
            .state
            .lock()
            .expect("wifi pool lock poisoned")
            .bump_credential_revision(device_key);
    }

    /// Removes the stored passphrase for `device_key` and disconnects any sticky connection to it.
    pub async fn clear_credential(&self, device_key: &str) -> WifiResult<bool> {
        self.clear_credential_internal(device_key, None).await
    }

    /// Removes the stored passphrase for `(device_key, expected_ssid)` after verifying that any
    /// active/sticky connection on `device_key` also matches `expected_ssid`.
    pub async fn clear_credential_matching_ssid(
        &self,
        device_key: &str,
        expected_ssid: &str,
    ) -> WifiResult<bool> {
        self.clear_credential_internal(device_key, Some(expected_ssid))
            .await
    }

    async fn clear_credential_internal(
        &self,
        device_key: &str,
        expected_ssid: Option<&str>,
    ) -> WifiResult<bool> {
        let _ = self
            .disconnect_internal(Some(device_key), None, expected_ssid)
            .await?;
        let removed = self
            .inner
            .secrets
            .remove(device_key)
            .map_err(|err| WifiError::Io(err.to_string()))?;
        self.inner.auth_tracker.on_credential_cleared(device_key);
        self.inner
            .state
            .lock()
            .expect("wifi pool lock poisoned")
            .bump_credential_revision(device_key);
        Ok(removed)
    }

    /// Enumerates and classifies all 802.11 interfaces under bounded timeout with monotonic check
    /// sequencing and peer-epoch tracking.
    pub async fn assess_host(&self) -> WifiResult<WifiHostAssessment> {
        self.assess_host_with_teardown().await.map(|(a, _)| a)
    }

    pub(super) async fn assess_host_with_teardown(
        &self,
    ) -> WifiResult<(WifiHostAssessment, Vec<String>)> {
        if !self.inner.backend.is_supported() {
            let _ = self
                .inner
                .permit
                .mark_unsupported(Instant::now(), PoolWriteCap::mint());
            return Ok((
                assess_interfaces(
                    false,
                    PrimaryUplinkKind::Unknown,
                    Vec::new(),
                    &UplinkHint::default(),
                    &self.inner.config.uplink_policy,
                    &HashSet::new(),
                    false,
                ),
                Vec::new(),
            ));
        }

        let (ticket, uplink_hint, managed_nics, scan_restricted, scan_permission_denied) = {
            let st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let ticket = self.inner.permit.begin_check(PoolWriteCap::mint());
            (
                ticket,
                st.uplink_hint.clone(),
                st.managed_nic_ids(),
                st.scan_restricted_by_location,
                st.scan_permission_denied,
            )
        };
        let inspect_timeout = self.inner.permit.config().inspect_timeout;
        let snapshot = match timeout(
            inspect_timeout,
            self.inner.backend.inspect_host(uplink_hint.clone()),
        )
        .await
        {
            Ok(Ok(snap)) => snap,
            Ok(Err(err)) => {
                return self.handle_inspect_error_ordered(ticket, err).await;
            }
            Err(_) => {
                let err = WifiError::Timeout("检查主上行与无线网卡状态超时".into());
                return self.handle_inspect_error_ordered(ticket, err).await;
            }
        };

        let mut assessment = assess_interfaces(
            true,
            snapshot.primary_uplink,
            snapshot.interfaces,
            &uplink_hint,
            &self.inner.config.uplink_policy,
            &managed_nics,
            scan_restricted,
        );
        if !assessment.eligible_nic_ids.is_empty() && !scan_restricted && scan_permission_denied {
            assessment.host_status = WifiDirectHostStatus::PermissionDenied;
        }

        let now = Instant::now();
        match self.inner.permit.update_from_assessment_ordered(
            ticket,
            assessment.clone(),
            now,
            PoolWriteCap::mint(),
        ) {
            PermitApplyOutcome::StaleDiscarded(current_snap) => {
                authoritative_from_discarded(current_snap, now)
            }
            PermitApplyOutcome::Applied {
                snapshot: permit_snap,
                invalidated,
            } => {
                if permit_snap.primary_uplink != PrimaryUplinkKind::Wired {
                    let disconnected = self.enforce_uplink_disabled_current().await;
                    Ok((assessment, disconnected))
                } else {
                    let _ = invalidated;
                    let _ = self.evict_ineligible_slots(&permit_snap).await;
                    let _ = self.inner.retry_dirty_cleanups().await;
                    Ok((assessment, Vec::new()))
                }
            }
        }
    }

    async fn handle_inspect_error_ordered(
        &self,
        ticket: PermitCheckTicket,
        err: WifiError,
    ) -> WifiResult<(WifiHostAssessment, Vec<String>)> {
        let now = Instant::now();
        match self.inner.permit.revoke_on_error_ordered(
            ticket,
            err.clone(),
            now,
            PoolWriteCap::mint(),
        ) {
            PermitApplyOutcome::Applied { .. } => {
                let _ = self.enforce_uplink_disabled_current().await;
                Err(err)
            }
            PermitApplyOutcome::StaleDiscarded(current_snap) => {
                authoritative_from_discarded(current_snap, now)
            }
        }
    }

    /// Runs a bounded Wi-Fi scan on one eligible `Idle` secondary NIC gated by a revocable permit.
    pub async fn scan(&self) -> WifiResult<WifiScanOutcome> {
        self.scan_internal(None, None).await
    }

    /// Runs a bounded Wi-Fi scan pinned to a specific eligible secondary NIC (used by `wifi-diag`).
    pub async fn scan_on_nic(
        &self,
        nic_id: &str,
        timeout_override: Option<Duration>,
    ) -> WifiResult<WifiScanOutcome> {
        self.scan_internal(Some(nic_id), timeout_override).await
    }

    async fn scan_internal(
        &self,
        target_nic: Option<&str>,
        timeout_override: Option<Duration>,
    ) -> WifiResult<WifiScanOutcome> {
        let assessment = self.assess_host().await?;
        if assessment.eligible_nic_ids.is_empty() {
            return Err(host_status_to_blocking_error(assessment.host_status));
        }

        let (nic_id, scan_gen, scan_permit) = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let chosen = if let Some(wanted) = target_nic {
                let matched = assessment
                    .eligible_nic_ids
                    .iter()
                    .find(|nic| nic.eq_ignore_ascii_case(wanted))
                    .cloned()
                    .ok_or_else(|| {
                        WifiError::PermissionDenied("目标网卡当前不符合独立副网卡安全条件".into())
                    })?;
                let is_idle = st
                    .slots
                    .get(matched.as_str())
                    .is_none_or(|slot| matches!(slot.phase, NicSlotPhase::Idle));
                if !is_idle {
                    return Err(WifiError::NicBusy("目标独立无线网卡正忙".into()));
                }
                matched
            } else {
                let Some(found) = assessment.eligible_nic_ids.iter().find(|nic| {
                    st.slots
                        .get(nic.as_str())
                        .is_none_or(|slot| matches!(slot.phase, NicSlotPhase::Idle))
                }) else {
                    return Err(WifiError::NicBusy(
                        "所有独立无线网卡均在连接或清理中，暂跳过扫描".into(),
                    ));
                };
                found.clone()
            };
            let permit = self
                .inner
                .permit
                .issue_nic_handle(&chosen, PoolWriteCap::mint())?;
            let gen_id = st.bump_gen();
            st.slots.insert(
                chosen.clone(),
                NicSlot {
                    generation: gen_id,
                    phase: NicSlotPhase::Scanning,
                },
            );
            (chosen, gen_id, permit)
        };

        let mut revert =
            SlotRevertGuard::new_scan(Arc::clone(&self.inner), nic_id.clone(), scan_gen);
        let scan_timeout = timeout_override.unwrap_or(self.inner.config.scan_timeout);
        let (cancel_permit, mut cancel_guard) = scan_permit.with_cancel_on_drop();
        let result = scan_permit
            .run_guarded(async {
                let res = self
                    .inner
                    .backend
                    .scan(&nic_id, scan_timeout, &cancel_permit, PoolWriteCap::mint())
                    .await;
                cancel_guard.defuse();
                res
            })
            .await;

        {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            st.reset_slot_if_gen(&nic_id, scan_gen);
            if scan_permit.check().is_ok() {
                match &result {
                    Ok(_) => {
                        st.scan_restricted_by_location = false;
                        st.scan_permission_denied = false;
                    }
                    Err(WifiError::LocationPermissionDenied(_)) => {
                        st.scan_restricted_by_location = true;
                        st.scan_permission_denied = false;
                    }
                    Err(WifiError::PermissionDenied(_)) => {
                        st.scan_permission_denied = true;
                        st.scan_restricted_by_location = false;
                    }
                    Err(_) => {}
                }
            }
        }
        revert.defuse();
        self.inner.slot_freed.notify_waiters();

        scan_permit.check()?;
        let aps = result?;
        Ok(WifiScanOutcome {
            aps,
            scanned_nic_id: nic_id,
            host_status: WifiDirectHostStatus::Ready,
            permit_generation: scan_permit.generation(),
        })
    }

    pub(super) fn build_lease_guard(
        &self,
        nic_id: String,
        generation: u64,
        device_key: String,
        lease: WifiLease,
        permit: WifiPermitLease,
    ) -> WifiLeaseGuard {
        WifiLeaseGuard {
            inner: Arc::clone(&self.inner),
            nic_id,
            generation,
            device_key,
            lease,
            permit,
            link_broken: false,
            released: false,
        }
    }
}

fn authoritative_from_discarded(
    current_snap: WifiPermitSnapshot,
    now: Instant,
) -> WifiResult<(WifiHostAssessment, Vec<String>)> {
    if !current_snap.is_fresh_at(now) {
        return Err(current_snap.blocking_error_at(now));
    }
    match current_snap.assessment {
        Some(assessment) => Ok((assessment, Vec::new())),
        None => Err(current_snap.blocking_error_at(now)),
    }
}

#[cfg(test)]
#[path = "pool_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pool_g3_tests.rs"]
mod g3_tests;
