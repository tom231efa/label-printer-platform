//! Single authoritative, revocable Wi-Fi Direct permit with generation numbering, check-order
//! sequencing, peer-epoch tracking, and evidence TTL.
//!
//! Security invariants:
//! - Default closed: before fresh host/uplink evidence is acquired, no permit is granted.
//! - Pool-only minting: constructing [`WifiPermitAuthority`] and minting any write permit
//!   ([`WifiPermitLease`], [`WifiCleanupPermit`], [`WifiRecoveryPermit`]) requires
//!   [`crate::wifi::pool::PoolWriteCap`], which only `crate::wifi::pool` can construct.
//! - Monotonic check ordering: each host inspection obtains a monotonically increasing
//!   [`PermitCheckTicket`] capturing `(seq, peer_epoch)` at launch. Results older than the last
//!   applied sequence number or from a superseded platform peer epoch are discarded so an earlier
//!   `Wired` check can never undo a newer revocation.
//! - Stale or failed evidence = no evidence: inspect failures, timeouts, incomplete snapshots,
//!   or TTL expiry immediately revoke the active permit and clear protection evidence.
//! - Generation monotonicity: any revocation, re-grant, primary-uplink transition, protection
//!   evidence transition, or narrowing of eligible/protected NICs increments `generation`,
//!   permanently invalidating earlier handles even if the host flaps back to wired.

#[path = "permit_leases.rs"]
mod leases;
#[path = "permit_snapshot.rs"]
mod snapshot;

pub use leases::{
    AgentSecondaryLinkRecord, CancelOnDrop, WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit,
    WifiWritePermit,
};
pub use snapshot::{
    DEFAULT_INSPECT_TIMEOUT, DEFAULT_PERMIT_EVIDENCE_TTL, DEFAULT_UPLINK_CHECK_INTERVAL,
    PermitApplyOutcome, PermitCheckTicket, WifiPermitConfig, WifiPermitSnapshot,
    host_status_to_blocking_error,
};

use crate::wifi::{
    PrimaryUplinkKind, WifiError, WifiNicRole, WifiResult, pool::PoolWriteCap,
    uplink::WifiHostAssessment,
};
use lp_agent_proto::WifiDirectHostStatus;
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::{sync::watch, time::Instant};

struct PermitOrderState {
    next_check_seq: u64,
    last_applied_seq: u64,
    peer_epoch: u64,
}

/// Process-wide single authority that issues, refreshes, and revokes Wi-Fi Direct permits.
///
/// Only `crate::wifi::pool` (holder of [`PoolWriteCap`]) may construct an authority or mint write
/// permits in production.
#[derive(Clone)]
pub struct WifiPermitAuthority {
    inner: Arc<PermitAuthorityInner>,
}

struct PermitAuthorityInner {
    tx: watch::Sender<WifiPermitSnapshot>,
    config: Mutex<WifiPermitConfig>,
    order: Mutex<PermitOrderState>,
    current_peer_epoch: Arc<AtomicU64>,
}

impl WifiPermitAuthority {
    fn build(config: WifiPermitConfig) -> Self {
        let (tx, _rx) = watch::channel(WifiPermitSnapshot::initial_closed());
        Self {
            inner: Arc::new(PermitAuthorityInner {
                tx,
                config: Mutex::new(config),
                order: Mutex::new(PermitOrderState {
                    next_check_seq: 0,
                    last_applied_seq: 0,
                    peer_epoch: 1,
                }),
                current_peer_epoch: Arc::new(AtomicU64::new(1)),
            }),
        }
    }

    /// Creates a new permit authority starting in the closed (`UplinkUnknown`) state.
    pub(crate) fn new(config: WifiPermitConfig, _cap: PoolWriteCap) -> Self {
        Self::build(config)
    }

    #[cfg(test)]
    pub(crate) fn new_for_tests(config: WifiPermitConfig) -> Self {
        Self::build(config)
    }

    /// Returns the active [`WifiPermitConfig`].
    pub fn config(&self) -> WifiPermitConfig {
        *self
            .inner
            .config
            .lock()
            .expect("wifi permit config lock poisoned")
    }

    /// Replaces the permit timing configuration.
    pub fn set_config(&self, config: WifiPermitConfig) {
        *self
            .inner
            .config
            .lock()
            .expect("wifi permit config lock poisoned") = config;
    }

    /// Returns a snapshot of the current permit state.
    pub fn snapshot(&self) -> WifiPermitSnapshot {
        self.inner.tx.borrow().clone()
    }

    /// Subscribes to permit state updates (used by `WifiPermitLease` and the WS session bridge).
    pub fn subscribe(&self) -> watch::Receiver<WifiPermitSnapshot> {
        self.inner.tx.subscribe()
    }

    /// Returns the current authoritative platform peer epoch.
    pub fn current_peer_epoch(&self) -> u64 {
        self.inner.current_peer_epoch.load(Ordering::Acquire)
    }

    /// Assigns a monotonically increasing sequence number and captures the current platform peer
    /// epoch at the start of an `inspect_host()` check.
    pub(crate) fn begin_check(&self, _cap: PoolWriteCap) -> PermitCheckTicket {
        self.begin_check_internal()
    }

    fn begin_check_internal(&self) -> PermitCheckTicket {
        let mut order = self
            .inner
            .order
            .lock()
            .expect("wifi permit order lock poisoned");
        order.next_check_seq = order.next_check_seq.saturating_add(1);
        PermitCheckTicket {
            seq: order.next_check_seq,
            peer_epoch: order.peer_epoch,
        }
    }

    /// Advances the platform peer epoch when the pool's `UplinkHint` changes and IMMEDIATELY
    /// invalidates every existing permit handle and cached protection evidence until a fresh host
    /// inspection completes under the new peer epoch.
    pub(crate) fn on_uplink_hint_changed(&self, _cap: PoolWriteCap) -> u64 {
        self.on_uplink_hint_changed_internal()
    }

    fn on_uplink_hint_changed_internal(&self) -> u64 {
        let mut order = self
            .inner
            .order
            .lock()
            .expect("wifi permit order lock poisoned");
        order.peer_epoch = order.peer_epoch.saturating_add(1);
        let new_epoch = order.peer_epoch;
        order.next_check_seq = order.next_check_seq.saturating_add(1);
        order.last_applied_seq = order.next_check_seq;
        self.inner
            .current_peer_epoch
            .store(new_epoch, Ordering::Release);

        let prev = self.inner.tx.borrow().clone();
        let (host_status, revoked_reason) = if prev.host_status == WifiDirectHostStatus::Unsupported
        {
            (WifiDirectHostStatus::Unsupported, WifiError::NotSupported)
        } else {
            (
                WifiDirectHostStatus::UplinkUnknown,
                WifiError::UplinkUnknown,
            )
        };
        let next = WifiPermitSnapshot {
            generation: prev.generation.wrapping_add(1).max(1),
            peer_epoch: new_epoch,
            host_status,
            primary_uplink: PrimaryUplinkKind::Unknown,
            eligible_nic_ids: BTreeSet::new(),
            protected_nic_ids: BTreeSet::new(),
            allowed: false,
            acquired_at: Some(Instant::now()),
            expires_at: None,
            revoked_reason: Some(revoked_reason),
            has_fresh_protection_evidence: false,
            assessment: None,
        };
        self.inner.tx.send_replace(next);
        new_epoch
    }

    /// Applies an ordered [`WifiHostAssessment`] only if `ticket.peer_epoch` still matches the
    /// current peer epoch and `ticket.seq` is strictly greater than `last_applied_seq`.
    pub(crate) fn update_from_assessment_ordered(
        &self,
        ticket: PermitCheckTicket,
        assessment: WifiHostAssessment,
        now: Instant,
        _cap: PoolWriteCap,
    ) -> PermitApplyOutcome {
        self.update_from_assessment_internal(ticket, assessment, now)
    }

    fn update_from_assessment_internal(
        &self,
        ticket: PermitCheckTicket,
        assessment: WifiHostAssessment,
        now: Instant,
    ) -> PermitApplyOutcome {
        let mut order = self
            .inner
            .order
            .lock()
            .expect("wifi permit order lock poisoned");
        if ticket.peer_epoch != order.peer_epoch || ticket.seq <= order.last_applied_seq {
            return PermitApplyOutcome::StaleDiscarded(self.inner.tx.borrow().clone());
        }
        order.last_applied_seq = ticket.seq;

        let cfg = self.config();
        let prev = self.inner.tx.borrow().clone();

        let eligible_nic_ids: BTreeSet<String> = if assessment.primary_uplink
            == PrimaryUplinkKind::Wired
            && matches!(
                assessment.host_status,
                WifiDirectHostStatus::Ready
                    | WifiDirectHostStatus::LocationPermissionDenied
                    | WifiDirectHostStatus::PermissionDenied
            ) {
            assessment.eligible_nic_ids.iter().cloned().collect()
        } else {
            BTreeSet::new()
        };

        let protected_nic_ids: BTreeSet<String> = assessment
            .interfaces
            .iter()
            .filter(|iface| iface.is_primary_uplink || iface.role == WifiNicRole::UplinkProtected)
            .map(|iface| iface.nic_id.clone())
            .collect();

        let allowed =
            assessment.primary_uplink == PrimaryUplinkKind::Wired && !eligible_nic_ids.is_empty();
        let has_fresh_protection_evidence = matches!(
            assessment.primary_uplink,
            PrimaryUplinkKind::Wired | PrimaryUplinkKind::Wireless
        );
        let revoked_reason = if allowed {
            None
        } else {
            Some(host_status_to_blocking_error(assessment.host_status))
        };

        let was_fresh = prev.is_fresh_at(now);
        let any_eligible_removed = prev
            .eligible_nic_ids
            .iter()
            .any(|old| !eligible_nic_ids.contains(old));
        let any_new_protected = protected_nic_ids
            .iter()
            .any(|p| !prev.protected_nic_ids.contains(p));
        let must_bump_gen = prev.generation == 0
            || prev.peer_epoch != ticket.peer_epoch
            || prev.allowed != allowed
            || prev.primary_uplink != assessment.primary_uplink
            || prev.has_fresh_protection_evidence != has_fresh_protection_evidence
            || !was_fresh
            || any_eligible_removed
            || any_new_protected;

        let generation = if must_bump_gen {
            prev.generation.wrapping_add(1).max(1)
        } else {
            prev.generation
        };
        let invalidated = (prev.allowed && !allowed) || any_eligible_removed || any_new_protected;

        let next = WifiPermitSnapshot {
            generation,
            peer_epoch: ticket.peer_epoch,
            host_status: assessment.host_status,
            primary_uplink: assessment.primary_uplink,
            eligible_nic_ids,
            protected_nic_ids,
            allowed,
            acquired_at: Some(now),
            expires_at: Some(now + cfg.evidence_ttl),
            revoked_reason,
            has_fresh_protection_evidence,
            assessment: Some(assessment),
        };
        self.inner.tx.send_replace(next.clone());
        PermitApplyOutcome::Applied {
            snapshot: next,
            invalidated,
        }
    }

    /// Revokes the permit for an ordered inspect failure/timeout only if `ticket` is still newer
    /// than the last applied sequence number and matches the current platform peer epoch.
    pub(crate) fn revoke_on_error_ordered(
        &self,
        ticket: PermitCheckTicket,
        err: WifiError,
        now: Instant,
        _cap: PoolWriteCap,
    ) -> PermitApplyOutcome {
        self.revoke_on_error_internal(Some(ticket), err, false, now)
    }

    /// Unconditionally revokes the permit right now with a fresh monotonic sequence number so no
    /// earlier-started in-flight check can overwrite this revocation.
    pub(crate) fn revoke_now(
        &self,
        err: WifiError,
        preserve_protection_evidence: bool,
        now: Instant,
        _cap: PoolWriteCap,
    ) -> WifiPermitSnapshot {
        match self.revoke_on_error_internal(None, err, preserve_protection_evidence, now) {
            PermitApplyOutcome::Applied { snapshot, .. }
            | PermitApplyOutcome::StaleDiscarded(snapshot) => snapshot,
        }
    }

    fn revoke_on_error_internal(
        &self,
        ticket: Option<PermitCheckTicket>,
        err: WifiError,
        preserve_protection_evidence: bool,
        now: Instant,
    ) -> PermitApplyOutcome {
        let mut order = self
            .inner
            .order
            .lock()
            .expect("wifi permit order lock poisoned");
        if let Some(t) = ticket {
            if t.peer_epoch != order.peer_epoch || t.seq <= order.last_applied_seq {
                return PermitApplyOutcome::StaleDiscarded(self.inner.tx.borrow().clone());
            }
            order.last_applied_seq = t.seq;
        } else {
            order.next_check_seq = order.next_check_seq.saturating_add(1);
            order.last_applied_seq = order.next_check_seq;
        }

        let prev = self.inner.tx.borrow().clone();
        let status = err
            .to_host_status()
            .unwrap_or(WifiDirectHostStatus::UplinkUnknown);
        let primary_uplink = match status {
            WifiDirectHostStatus::WirelessUplinkDisabled => PrimaryUplinkKind::Wireless,
            _ => PrimaryUplinkKind::Unknown,
        };
        let keep_evidence = preserve_protection_evidence
            && prev.matches_peer_epoch(order.peer_epoch)
            && prev.has_fresh_protection_evidence
            && prev.is_fresh_at(now);
        let synthetic_assessment = WifiHostAssessment {
            primary_uplink,
            host_status: status,
            interfaces: if keep_evidence {
                prev.assessment
                    .as_ref()
                    .map(|a| a.interfaces.clone())
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
            eligible_nic_ids: Vec::new(),
            scan_restricted_by_location: status == WifiDirectHostStatus::LocationPermissionDenied,
        };
        let next = WifiPermitSnapshot {
            generation: prev.generation.wrapping_add(1).max(1),
            peer_epoch: order.peer_epoch,
            host_status: status,
            primary_uplink,
            eligible_nic_ids: BTreeSet::new(),
            protected_nic_ids: if keep_evidence {
                prev.protected_nic_ids
            } else {
                BTreeSet::new()
            },
            allowed: false,
            acquired_at: Some(now),
            expires_at: if keep_evidence { prev.expires_at } else { None },
            revoked_reason: Some(err),
            has_fresh_protection_evidence: keep_evidence,
            assessment: Some(synthetic_assessment),
        };
        self.inner.tx.send_replace(next.clone());
        PermitApplyOutcome::Applied {
            snapshot: next,
            invalidated: prev.allowed || !prev.eligible_nic_ids.is_empty(),
        }
    }

    /// Marks the backend as unsupported on this host (always closed).
    pub(crate) fn mark_unsupported(&self, now: Instant, cap: PoolWriteCap) -> WifiPermitSnapshot {
        self.revoke_now(WifiError::NotSupported, false, now, cap)
    }

    /// Issues a revocable [`WifiPermitLease`] bound to `nic_id` and the current permit generation.
    pub(crate) fn issue_nic_handle(
        &self,
        nic_id: &str,
        _cap: PoolWriteCap,
    ) -> WifiResult<WifiPermitLease> {
        self.issue_nic_handle_internal(nic_id)
    }

    fn issue_nic_handle_internal(&self, nic_id: &str) -> WifiResult<WifiPermitLease> {
        let now = Instant::now();
        let live_epoch = self.current_peer_epoch();
        let snap = self.inner.tx.borrow().clone();
        if !snap.matches_peer_epoch(live_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if !snap.is_active_at(now) {
            return Err(snap.blocking_error_at(now));
        }
        if snap.is_nic_protected(nic_id) {
            return Err(WifiError::PermissionDenied(
                "目标无线网卡已变为受保护上行网卡".into(),
            ));
        }
        if !snap.is_nic_eligible_at(nic_id, now) {
            return Err(WifiError::NoDedicatedNic);
        }
        Ok(WifiPermitLease {
            rx: self.inner.tx.subscribe(),
            generation: snap.generation,
            peer_epoch: live_epoch,
            live_peer_epoch: Arc::clone(&self.inner.current_peer_epoch),
            nic_id: Some(nic_id.to_owned()),
            cancel_tokens: Vec::new(),
            #[cfg(test)]
            _test_keepalive: None,
        })
    }

    /// Issues a revocable [`WifiPermitLease`] bound to the current generation without pinning to a
    /// single NIC.
    pub(crate) fn issue_general_handle(&self, _cap: PoolWriteCap) -> WifiResult<WifiPermitLease> {
        let now = Instant::now();
        let live_epoch = self.current_peer_epoch();
        let snap = self.inner.tx.borrow().clone();
        if !snap.matches_peer_epoch(live_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if !snap.is_active_at(now) {
            return Err(snap.blocking_error_at(now));
        }
        Ok(WifiPermitLease {
            rx: self.inner.tx.subscribe(),
            generation: snap.generation,
            peer_epoch: live_epoch,
            live_peer_epoch: Arc::clone(&self.inner.current_peer_epoch),
            nic_id: None,
            cancel_tokens: Vec::new(),
            #[cfg(test)]
            _test_keepalive: None,
        })
    }

    /// Issues a [`WifiCleanupPermit`] ONLY when BOTH fresh primary-uplink protection evidence
    /// under the current peer epoch proves `record.nic_id()` is unprotected AND `record` proves
    /// this agent created the link.
    pub(crate) fn issue_cleanup_permit(
        &self,
        record: AgentSecondaryLinkRecord,
        _cap: PoolWriteCap,
    ) -> WifiResult<WifiCleanupPermit> {
        self.issue_cleanup_permit_internal(record)
    }

    fn issue_cleanup_permit_internal(
        &self,
        record: AgentSecondaryLinkRecord,
    ) -> WifiResult<WifiCleanupPermit> {
        let now = Instant::now();
        let live_epoch = self.current_peer_epoch();
        let snap = self.inner.tx.borrow().clone();
        if !snap.matches_peer_epoch(live_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if !snap.can_safely_cleanup_nic_at(record.nic_id(), now) {
            if snap.is_nic_protected(record.nic_id()) {
                return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
            }
            return Err(WifiError::PermissionDenied(
                "缺少有效的主上行保护证据，拒绝断开无线网卡".into(),
            ));
        }
        Ok(WifiCleanupPermit {
            rx: self.inner.tx.subscribe(),
            generation: snap.generation,
            peer_epoch: live_epoch,
            live_peer_epoch: Arc::clone(&self.inner.current_peer_epoch),
            record,
            cancel_tokens: Vec::new(),
        })
    }

    /// Issues a [`WifiRecoveryPermit`] ONLY when fresh protection evidence under the current peer
    /// epoch proves wired uplink, excluding `excluded_in_use_nics` currently held by this run.
    pub(crate) fn issue_recovery_permit(
        &self,
        excluded_in_use_nics: BTreeSet<String>,
        _cap: PoolWriteCap,
    ) -> WifiResult<WifiRecoveryPermit> {
        self.issue_recovery_permit_internal(excluded_in_use_nics)
    }

    fn issue_recovery_permit_internal(
        &self,
        excluded_in_use_nics: BTreeSet<String>,
    ) -> WifiResult<WifiRecoveryPermit> {
        let now = Instant::now();
        let live_epoch = self.current_peer_epoch();
        let snap = self.inner.tx.borrow().clone();
        if !snap.matches_peer_epoch(live_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if !snap.can_safely_recover_leftover_at(now) {
            return Err(snap.blocking_error_at(now));
        }
        Ok(WifiRecoveryPermit {
            rx: self.inner.tx.subscribe(),
            generation: snap.generation,
            peer_epoch: live_epoch,
            live_peer_epoch: Arc::clone(&self.inner.current_peer_epoch),
            excluded_in_use_nics,
            cancel_tokens: Vec::new(),
        })
    }

    #[cfg(test)]
    pub(crate) fn begin_check_for_tests(&self) -> PermitCheckTicket {
        self.begin_check_internal()
    }

    #[cfg(test)]
    pub(crate) fn on_uplink_hint_changed_for_tests(&self) -> u64 {
        self.on_uplink_hint_changed_internal()
    }

    #[cfg(test)]
    pub(crate) fn update_from_assessment_ordered_for_tests(
        &self,
        ticket: PermitCheckTicket,
        assessment: WifiHostAssessment,
        now: Instant,
    ) -> PermitApplyOutcome {
        self.update_from_assessment_internal(ticket, assessment, now)
    }

    #[cfg(test)]
    pub(crate) fn update_from_assessment_for_tests(
        &self,
        assessment: WifiHostAssessment,
        now: Instant,
    ) -> (WifiPermitSnapshot, bool) {
        let ticket = self.begin_check_internal();
        match self.update_from_assessment_internal(ticket, assessment, now) {
            PermitApplyOutcome::Applied {
                snapshot,
                invalidated,
            } => (snapshot, invalidated),
            PermitApplyOutcome::StaleDiscarded(snapshot) => (snapshot, false),
        }
    }

    #[cfg(test)]
    pub(crate) fn revoke_on_error_for_tests(
        &self,
        err: WifiError,
        now: Instant,
    ) -> WifiPermitSnapshot {
        match self.revoke_on_error_internal(None, err, false, now) {
            PermitApplyOutcome::Applied { snapshot, .. }
            | PermitApplyOutcome::StaleDiscarded(snapshot) => snapshot,
        }
    }

    #[cfg(test)]
    pub(crate) fn issue_nic_handle_for_tests(&self, nic_id: &str) -> WifiResult<WifiPermitLease> {
        self.issue_nic_handle_internal(nic_id)
    }

    #[cfg(test)]
    pub(crate) fn issue_cleanup_permit_for_tests(
        &self,
        nic_id: &str,
        device_key: &str,
        ssid: &str,
    ) -> WifiResult<WifiCleanupPermit> {
        let record = AgentSecondaryLinkRecord::new_for_tests(
            nic_id.to_owned(),
            device_key.to_owned(),
            ssid.to_owned(),
            1,
        )?;
        self.issue_cleanup_permit_internal(record)
    }

    #[cfg(test)]
    pub(crate) fn issue_recovery_permit_for_tests(&self) -> WifiResult<WifiRecoveryPermit> {
        self.issue_recovery_permit_internal(BTreeSet::new())
    }

    #[cfg(test)]
    pub(crate) fn issue_recovery_permit_excluding_for_tests(
        &self,
        excluded_in_use_nics: BTreeSet<String>,
    ) -> WifiResult<WifiRecoveryPermit> {
        self.issue_recovery_permit_internal(excluded_in_use_nics)
    }
}

#[cfg(test)]
#[path = "permit_tests.rs"]
mod tests;
