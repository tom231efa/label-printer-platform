//! Permit timing configuration, ordered check tickets, and immutable snapshots for
//! [`crate::wifi::permit::WifiPermitAuthority`].

use crate::wifi::{PrimaryUplinkKind, WifiError, uplink::WifiHostAssessment};
use lp_agent_proto::WifiDirectHostStatus;
use std::{collections::BTreeSet, time::Duration};
use tokio::time::Instant;

/// Default periodic uplink check interval (5 s).
pub const DEFAULT_UPLINK_CHECK_INTERVAL: Duration = Duration::from_secs(5);
/// Default evidence TTL (12.5 s, slightly longer than two check intervals).
pub const DEFAULT_PERMIT_EVIDENCE_TTL: Duration = Duration::from_millis(12_500);
/// Default bounded timeout for a single `inspect_host()` probe (4 s).
pub const DEFAULT_INSPECT_TIMEOUT: Duration = Duration::from_secs(4);

/// Timing parameters controlling the Wi-Fi Direct uplink monitor and permit evidence freshness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WifiPermitConfig {
    pub check_interval: Duration,
    pub evidence_ttl: Duration,
    pub inspect_timeout: Duration,
}

impl Default for WifiPermitConfig {
    fn default() -> Self {
        Self {
            check_interval: DEFAULT_UPLINK_CHECK_INTERVAL,
            evidence_ttl: DEFAULT_PERMIT_EVIDENCE_TTL,
            inspect_timeout: DEFAULT_INSPECT_TIMEOUT,
        }
    }
}

impl WifiPermitConfig {
    /// Derives a coherent `(check_interval, evidence_ttl, inspect_timeout)` tuple from a
    /// configured uplink check interval so evidence TTL is slightly longer than the check cadence.
    pub fn from_check_interval(check_interval: Duration) -> Self {
        let interval = check_interval.max(Duration::from_millis(20));
        let inspect_timeout = interval.clamp(Duration::from_millis(80), DEFAULT_INSPECT_TIMEOUT);
        let evidence_ttl = (interval * 2 + interval / 2).max(Duration::from_millis(120));
        Self {
            check_interval: interval,
            evidence_ttl,
            inspect_timeout,
        }
    }
}

/// Maps a non-ready [`WifiDirectHostStatus`] to its corresponding fail-closed [`WifiError`].
pub fn host_status_to_blocking_error(status: WifiDirectHostStatus) -> WifiError {
    match status {
        WifiDirectHostStatus::Unsupported => WifiError::NotSupported,
        WifiDirectHostStatus::WirelessUplinkDisabled => WifiError::WirelessUplinkDisabled,
        WifiDirectHostStatus::UplinkUnknown => WifiError::UplinkUnknown,
        WifiDirectHostStatus::UserWifiBusy => WifiError::UserWifiBusy,
        _ => WifiError::NoDedicatedNic,
    }
}

/// Sequence number and platform peer epoch captured when a host/uplink inspection starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PermitCheckTicket {
    pub seq: u64,
    pub peer_epoch: u64,
}

/// Outcome of applying an ordered inspection result to
/// [`crate::wifi::permit::WifiPermitAuthority`].
#[derive(Debug, Clone)]
pub enum PermitApplyOutcome {
    /// This inspection was strictly newer than the last applied result and matched the current
    /// platform peer epoch, so its snapshot became authoritative.
    Applied {
        snapshot: WifiPermitSnapshot,
        invalidated: bool,
    },
    /// This inspection was out-of-order or belonged to a superseded platform peer epoch and was
    /// discarded; callers must use the returned authoritative current snapshot instead.
    StaleDiscarded(WifiPermitSnapshot),
}

/// Immutable snapshot of the process-wide Wi-Fi Direct permit state.
#[derive(Debug, Clone)]
pub struct WifiPermitSnapshot {
    /// Monotonic generation bumped on revocation, re-grant, peer-epoch change, or NIC eligibility narrowing.
    pub generation: u64,
    /// Platform peer epoch under which this snapshot's evidence was acquired (`0` = no peer yet).
    pub peer_epoch: u64,
    /// Host Wi-Fi Direct status derived from the latest evidence.
    pub host_status: WifiDirectHostStatus,
    /// Host primary uplink medium derived from the latest evidence.
    pub primary_uplink: PrimaryUplinkKind,
    /// Specific NIC IDs permitted for Wi-Fi Direct operations under this generation.
    pub eligible_nic_ids: BTreeSet<String>,
    /// Specific NIC IDs explicitly identified as primary/protected uplink interfaces.
    pub protected_nic_ids: BTreeSet<String>,
    /// Whether Wi-Fi Direct operations are currently allowed (subject to `expires_at`).
    pub allowed: bool,
    /// Timestamp when the underlying host/uplink evidence was acquired.
    pub acquired_at: Option<Instant>,
    /// Deadline after which evidence is considered stale (= revoked).
    pub expires_at: Option<Instant>,
    /// Explicit revocation error when the latest inspect failed, timed out, or closed.
    pub revoked_reason: Option<WifiError>,
    /// True when the latest unexpired inspect proved a concrete uplink medium (`Wired` or
    /// `Wireless`) and produced primary-uplink protection evidence for guarded cleanup.
    pub has_fresh_protection_evidence: bool,
    /// Full assessment corresponding to this snapshot when available.
    pub assessment: Option<WifiHostAssessment>,
}

impl WifiPermitSnapshot {
    pub(super) fn initial_closed() -> Self {
        Self {
            generation: 0,
            peer_epoch: 0,
            host_status: WifiDirectHostStatus::UplinkUnknown,
            primary_uplink: PrimaryUplinkKind::Unknown,
            eligible_nic_ids: BTreeSet::new(),
            protected_nic_ids: BTreeSet::new(),
            allowed: false,
            acquired_at: None,
            expires_at: None,
            revoked_reason: Some(WifiError::UplinkUnknown),
            has_fresh_protection_evidence: false,
            assessment: None,
        }
    }

    /// Returns `true` when this snapshot's evidence belongs to `current_peer_epoch`.
    pub const fn matches_peer_epoch(&self, current_peer_epoch: u64) -> bool {
        current_peer_epoch != 0 && self.peer_epoch == current_peer_epoch
    }

    /// Returns `true` when the underlying evidence has been acquired and has not expired.
    pub fn is_fresh_at(&self, now: Instant) -> bool {
        self.expires_at.is_some_and(|exp| now <= exp)
    }

    /// Returns `true` when the permit is currently granted, unrevoked, and unexpired.
    pub fn is_active_at(&self, now: Instant) -> bool {
        self.allowed && self.revoked_reason.is_none() && self.is_fresh_at(now)
    }

    /// Returns the effective host status accounting for evidence expiration.
    pub fn effective_host_status_at(&self, now: Instant) -> WifiDirectHostStatus {
        if self.host_status == WifiDirectHostStatus::Unsupported {
            return WifiDirectHostStatus::Unsupported;
        }
        if !self.is_fresh_at(now) {
            return match self
                .revoked_reason
                .as_ref()
                .and_then(WifiError::to_host_status)
            {
                Some(status) => status,
                None => WifiDirectHostStatus::UplinkUnknown,
            };
        }
        self.host_status
    }

    /// Returns the fail-closed [`WifiError`] explaining why the permit is not active at `now`.
    pub fn blocking_error_at(&self, now: Instant) -> WifiError {
        if !self.is_fresh_at(now) {
            return self
                .revoked_reason
                .clone()
                .unwrap_or(WifiError::UplinkUnknown);
        }
        if let Some(ref err) = self.revoked_reason {
            return err.clone();
        }
        host_status_to_blocking_error(self.host_status)
    }

    /// Returns `true` when `nic_id` is explicitly protected in this snapshot.
    pub fn is_nic_protected(&self, nic_id: &str) -> bool {
        self.protected_nic_ids
            .iter()
            .any(|p| p.eq_ignore_ascii_case(nic_id))
    }

    /// Returns `true` when `nic_id` is in the currently eligible set (and not protected).
    pub fn is_nic_eligible_at(&self, nic_id: &str, now: Instant) -> bool {
        self.is_active_at(now)
            && !self.is_nic_protected(nic_id)
            && self
                .eligible_nic_ids
                .iter()
                .any(|e| e.eq_ignore_ascii_case(nic_id))
    }

    /// Returns `true` when fresh protection evidence proves `nic_id` is NOT the primary uplink
    /// so guarded teardown of an agent-established secondary connection may proceed.
    pub fn can_safely_cleanup_nic_at(&self, nic_id: &str, now: Instant) -> bool {
        self.has_fresh_protection_evidence
            && self.is_fresh_at(now)
            && !self.is_nic_protected(nic_id)
    }

    /// Returns `true` when fresh protection evidence proves the host is currently on wired
    /// Ethernet so startup/setup crash-leftover recovery may safely run.
    pub fn can_safely_recover_leftover_at(&self, now: Instant) -> bool {
        self.has_fresh_protection_evidence
            && self.is_fresh_at(now)
            && self.primary_uplink == PrimaryUplinkKind::Wired
    }
}
