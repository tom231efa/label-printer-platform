//! Explicit cleanup and disconnect outcome types for Wi-Fi Direct secondary NICs.

use super::WifiError;

/// Outcome of a guarded single-NIC disconnect operation (`WifiDirectBackend::disconnect`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiDisconnectOutcome {
    /// Agent-established secondary association was disconnected and OS route/DNS settings restored
    /// (or the NIC was already disconnected and its isolation snapshot was restored).
    Cleaned,
    /// Live OS association check showed that another (user/external) connection now owns the NIC,
    /// zero NIC writes were executed, and no interface-level restore baseline remains pending.
    SupersededByOtherConnection,
    /// Live OS association check showed that another (user/external) connection now owns the NIC:
    /// zero OS writes were executed so the user's Wi-Fi is untouched, while the agent's earlier
    /// interface-level IP/DNS isolation snapshot remains persisted and pending restoration once
    /// the NIC is no longer occupied.
    SupersededInterfaceRestorePending,
}

/// Explicit outcome of shutdown cleanup or startup leftover recovery so callers never mistake
/// deferred/pending cleanup for completed restoration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WifiCleanupStatus {
    /// All targeted agent-managed links and leftover isolation records were cleanly restored or
    /// confirmed superseded without leaving pending entries.
    Cleaned,
    /// Cleanup could not be completed safely right now (for example missing/wireless/unknown
    /// primary-uplink protection evidence, a protected primary NIC, NetworkManager unavailable, or
    /// unverifiable live association); records remain preserved for a later safe retry.
    PendingCleanup { reason: String },
    /// An OS or backend failure prevented cleanup from completing.
    Failed { reason: String },
}

impl WifiCleanupStatus {
    /// Returns `true` ONLY when cleanup completed with zero remaining pending items.
    pub const fn is_cleaned(&self) -> bool {
        matches!(self, Self::Cleaned)
    }

    /// Returns `true` when cleanup was deferred safely with pending records preserved.
    pub const fn is_pending(&self) -> bool {
        matches!(self, Self::PendingCleanup { .. })
    }

    /// Returns the human-readable reason for non-clean outcomes.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Cleaned => None,
            Self::PendingCleanup { reason } | Self::Failed { reason } => Some(reason.as_str()),
        }
    }

    /// Stable snake_case diagnostic status tag (`"cleaned"` / `"pending_cleanup"` / `"failed"`).
    pub const fn status_tag(&self) -> &'static str {
        match self {
            Self::Cleaned => "cleaned",
            Self::PendingCleanup { .. } => "pending_cleanup",
            Self::Failed { .. } => "failed",
        }
    }

    /// Classifies a backend/permit [`WifiError`] encountered during cleanup or recovery into
    /// `PendingCleanup` vs `Failed`.
    pub(crate) fn from_error(err: &WifiError) -> Self {
        match err {
            WifiError::WirelessUplinkDisabled
            | WifiError::UplinkUnknown
            | WifiError::NoDedicatedNic
            | WifiError::UserWifiBusy
            | WifiError::PermissionDenied(_)
            | WifiError::LocationPermissionDenied(_)
            | WifiError::NmUnavailable(_)
            | WifiError::Disconnected(_) => Self::PendingCleanup {
                reason: err.to_string(),
            },
            _ => Self::Failed {
                reason: err.to_string(),
            },
        }
    }

    /// Converts this status into a [`WifiResult<()>`] that returns `Ok(())` ONLY on `Cleaned`.
    pub(crate) fn into_result(self) -> super::WifiResult<()> {
        match self {
            Self::Cleaned => Ok(()),
            Self::PendingCleanup { reason } => Err(WifiError::PermissionDenied(reason)),
            Self::Failed { reason } => Err(WifiError::Io(reason)),
        }
    }
}
