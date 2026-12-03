//! Internal slot state machine, per-NIC cleanup lock registry, and idle-timeout timer for
//! [`crate::wifi::pool::WifiConnectionPool`].

use super::guards::CleanupTicket;
use crate::wifi::{
    UplinkHint, WifiDirectBackend, WifiError, WifiLease, WifiResult,
    permit::WifiPermitAuthority,
    secrets::{WifiAuthTracker, WifiSecretStore},
    uplink::WifiDirectConfig,
};
use lp_agent_proto::{
    CatalogWifiDirectRule, ScannedWifiAp, SecretPassphrase, WifiDirectHostStatus, WifiSecurityKind,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::{Arc, Mutex, Weak, atomic::AtomicBool},
    time::Duration,
};
use tokio::{
    sync::{Notify, broadcast},
    time::Instant,
};

/// Purpose of acquiring a Wi-Fi Direct connection from [`crate::wifi::pool::WifiConnectionPool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiAcquirePurpose {
    /// Active print job: connects on demand, refreshes sticky deadline on release, blocks manual
    /// disconnect with [`WifiError::DeviceBusyPrinting`].
    PrintJob,
    /// Interactive probe, credential verification, or maintenance op: connects on demand and
    /// refreshes sticky deadline on release.
    InteractiveOp,
    /// Background periodic status poll (`no_connect == true`): NEVER triggers a connect or SSID
    /// switch and NEVER extends the sticky idle timeout.
    BackgroundPoll,
}

/// Request parameters for [`crate::wifi::pool::WifiConnectionPool::acquire`].
pub struct WifiAcquireRequest<'a> {
    pub device_key: &'a str,
    pub ssid: &'a str,
    pub bssid: Option<&'a str>,
    pub security: WifiSecurityKind,
    /// Optional catalog rule used for single-attempt documented default password resolution.
    pub catalog_rule: Option<&'a CatalogWifiDirectRule>,
    /// Optional explicit passphrase override (for `wifi.set_credential` verification before save).
    pub explicit_passphrase: Option<&'a SecretPassphrase>,
    pub purpose: WifiAcquirePurpose,
    pub connect_timeout: Option<Duration>,
}

/// Outcome of one bounded [`crate::wifi::pool::WifiConnectionPool::scan`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiScanOutcome {
    pub aps: Vec<ScannedWifiAp>,
    pub scanned_nic_id: String,
    pub host_status: WifiDirectHostStatus,
    /// Authoritative permit generation verified before returning this scan result.
    pub permit_generation: u64,
}

/// Diagnostic snapshot of one managed secondary NIC slot inside
/// [`crate::wifi::pool::WifiConnectionPool`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PoolSlotSummary {
    Idle,
    Scanning,
    Connecting {
        device_key: String,
        ssid: String,
    },
    ActiveBusy {
        device_key: String,
        ssid: String,
        purpose: WifiAcquirePurpose,
    },
    StickyIdle {
        device_key: String,
        ssid: String,
    },
    Cleaning {
        device_key: String,
        ssid: String,
    },
    DirtyUncleaned {
        device_key: String,
        ssid: String,
    },
}

pub(super) enum NicSlotPhase {
    Idle,
    Scanning,
    Connecting {
        device_key: String,
        ssid: String,
        revoked: bool,
    },
    ActiveBusy {
        device_key: String,
        lease: WifiLease,
        purpose: WifiAcquirePurpose,
        preserved_sticky_expiry: Option<Instant>,
        credential_revision: u64,
    },
    StickyIdle {
        device_key: String,
        lease: WifiLease,
        idle_since: Instant,
        expires_at: Instant,
        credential_revision: u64,
    },
    /// Guarded disconnect/restore is currently executing under a single [`CleanupTicket`].
    Cleaning {
        device_key: String,
        ssid: String,
    },
    /// Previous disconnect/restore was guard-refused, cancelled, or failed; NIC cannot be reused
    /// until a subsequent guarded retry succeeds.
    DirtyUncleaned {
        device_key: String,
        ssid: String,
    },
}

pub(super) struct NicSlot {
    pub(super) generation: u64,
    pub(super) phase: NicSlotPhase,
}

pub(super) struct PoolState {
    pub(super) uplink_hint: UplinkHint,
    pub(super) scan_restricted_by_location: bool,
    pub(super) scan_permission_denied: bool,
    pub(super) slots: BTreeMap<String, NicSlot>,
    pub(super) credential_revisions: HashMap<String, u64>,
    pub(super) next_gen: u64,
}

pub(super) enum ReserveSlotOutcome {
    /// Reserved an idle NIC directly into `Connecting`.
    Connecting {
        nic_id: String,
        gen_id: u64,
        uplink_hint: UplinkHint,
    },
    /// Transitioned a `StickyIdle` NIC into `Cleaning` for preemption or stale-SSID/new-password
    /// reconnect, owned by an RAII [`CleanupTicket`].
    PreemptCleaning {
        ticket: CleanupTicket,
        emit_victim_disconnect: bool,
    },
    /// At least one eligible NIC is currently finishing cleanup (`Cleaning` or revoked
    /// `Connecting`); caller should await `slot_freed` and retry.
    WaitForCleanup,
}

impl PoolState {
    pub(super) fn credential_revision(&self, device_key: &str) -> u64 {
        self.credential_revisions
            .get(&device_key.trim().to_ascii_lowercase())
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn bump_credential_revision(&mut self, device_key: &str) -> u64 {
        let key = device_key.trim().to_ascii_lowercase();
        let entry = self.credential_revisions.entry(key).or_insert(0);
        *entry = entry.wrapping_add(1).max(1);
        *entry
    }

    pub(super) fn tracked_slot_ssid(&self, device_key: &str) -> Option<String> {
        let key = device_key.trim();
        self.slots.values().find_map(|slot| match &slot.phase {
            NicSlotPhase::Connecting {
                device_key: dk,
                ssid,
                ..
            }
            | NicSlotPhase::Cleaning {
                device_key: dk,
                ssid,
            }
            | NicSlotPhase::DirtyUncleaned {
                device_key: dk,
                ssid,
            } if dk.eq_ignore_ascii_case(key) => Some(ssid.clone()),
            NicSlotPhase::ActiveBusy {
                device_key: dk,
                lease,
                ..
            }
            | NicSlotPhase::StickyIdle {
                device_key: dk,
                lease,
                ..
            } if dk.eq_ignore_ascii_case(key) => Some(lease.ssid.clone()),
            _ => None,
        })
    }

    pub(super) fn bump_gen(&mut self) -> u64 {
        self.next_gen = self.next_gen.wrapping_add(1).max(1);
        self.next_gen
    }

    pub(super) fn reset_slot_if_gen(&mut self, nic_id: &str, expected_gen: u64) -> bool {
        let matches = self
            .slots
            .get(nic_id)
            .is_some_and(|slot| slot.generation == expected_gen);
        if !matches {
            return false;
        }
        let new_gen = self.bump_gen();
        if let Some(slot) = self.slots.get_mut(nic_id) {
            slot.generation = new_gen;
            slot.phase = NicSlotPhase::Idle;
        }
        true
    }

    pub(super) fn mark_dirty_if_gen(
        &mut self,
        nic_id: &str,
        expected_gen: u64,
        device_key: String,
        ssid: String,
    ) -> bool {
        let matches = self
            .slots
            .get(nic_id)
            .is_some_and(|slot| slot.generation == expected_gen);
        if !matches {
            return false;
        }
        let new_gen = self.bump_gen();
        if let Some(slot) = self.slots.get_mut(nic_id) {
            slot.generation = new_gen;
            slot.phase = NicSlotPhase::DirtyUncleaned { device_key, ssid };
        }
        true
    }

    pub(super) fn managed_nic_ids(&self) -> HashSet<String> {
        self.slots
            .iter()
            .filter_map(|(nic_id, slot)| match slot.phase {
                NicSlotPhase::Connecting { .. }
                | NicSlotPhase::ActiveBusy { .. }
                | NicSlotPhase::StickyIdle { .. }
                | NicSlotPhase::Cleaning { .. }
                | NicSlotPhase::DirtyUncleaned { .. } => Some(nic_id.clone()),
                NicSlotPhase::Idle | NicSlotPhase::Scanning => None,
            })
            .collect()
    }

    /// Checks whether `device_key` is already held on an eligible slot.
    ///
    /// Never reuses a `StickyIdle` lease when `require_reassociate` is `true` (for example when
    /// verifying a newly supplied passphrase), when `required_nic` pins a different NIC, or when
    /// that specific NIC left `eligible_nic_ids` or became protected.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_claim_existing_device(
        &mut self,
        device_key: &str,
        ssid: &str,
        purpose: WifiAcquirePurpose,
        require_reassociate: bool,
        required_nic: Option<&str>,
        eligible_nic_ids: &BTreeSet<String>,
        protected_nic_ids: &BTreeSet<String>,
    ) -> WifiResult<Option<(String, u64, WifiLease)>> {
        let current_cred_rev = self.credential_revision(device_key);
        let existing_nic = self
            .slots
            .iter()
            .find_map(|(nic_id, slot)| match &slot.phase {
                NicSlotPhase::ActiveBusy {
                    device_key: dk,
                    purpose: existing_purpose,
                    ..
                } if dk == device_key => {
                    Some((nic_id.clone(), Some(*existing_purpose), false, false))
                }
                NicSlotPhase::Connecting {
                    device_key: dk,
                    revoked,
                    ..
                } if dk == device_key => Some((nic_id.clone(), None, true, *revoked)),
                NicSlotPhase::StickyIdle {
                    device_key: dk,
                    lease,
                    credential_revision,
                    ..
                } if !require_reassociate
                    && *credential_revision == current_cred_rev
                    && dk == device_key
                    && lease.ssid == ssid
                    && required_nic.is_none_or(|req_nic| nic_id.eq_ignore_ascii_case(req_nic)) =>
                {
                    Some((nic_id.clone(), None, false, false))
                }
                _ => None,
            });

        let Some((nic_id, active_purpose, is_connecting, connect_revoked)) = existing_nic else {
            return Ok(None);
        };
        if let Some(p) = active_purpose {
            return Err(match p {
                WifiAcquirePurpose::PrintJob => WifiError::DeviceBusyPrinting,
                _ => WifiError::NicBusy("该设备正在执行无线直连操作".into()),
            });
        }
        if is_connecting {
            if connect_revoked {
                return Ok(None);
            }
            return Err(WifiError::NicBusy("正在连接该设备".into()));
        }

        // Verify this specific NIC is STILL eligible and NOT protected before reusing StickyIdle!
        let nic_protected = protected_nic_ids
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&nic_id));
        let nic_eligible = !nic_protected
            && eligible_nic_ids
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&nic_id));
        if !nic_eligible {
            let new_gen = self.bump_gen();
            if let Some(slot) = self.slots.get_mut(&nic_id) {
                slot.generation = new_gen;
                let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
                if let NicSlotPhase::StickyIdle {
                    device_key: dk,
                    lease,
                    ..
                } = prev
                {
                    slot.phase = NicSlotPhase::DirtyUncleaned {
                        device_key: dk,
                        ssid: lease.ssid,
                    };
                }
            }
            return Ok(None);
        }

        let new_gen = self.bump_gen();
        let slot = self.slots.get_mut(&nic_id).expect("checked");
        slot.generation = new_gen;
        let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
        if let NicSlotPhase::StickyIdle {
            device_key: dk,
            lease,
            expires_at,
            credential_revision,
            ..
        } = prev
        {
            slot.phase = NicSlotPhase::ActiveBusy {
                device_key: dk,
                lease: lease.clone(),
                purpose,
                preserved_sticky_expiry: (purpose == WifiAcquirePurpose::BackgroundPoll)
                    .then_some(expires_at),
                credential_revision,
            };
            return Ok(Some((nic_id, new_gen, lease)));
        }
        Ok(None)
    }
}

pub(super) struct PoolInner {
    pub(super) backend: Arc<dyn WifiDirectBackend>,
    pub(super) secrets: Arc<WifiSecretStore>,
    pub(super) auth_tracker: WifiAuthTracker,
    pub(super) config: WifiDirectConfig,
    pub(super) permit: WifiPermitAuthority,
    pub(super) recovery_pending: AtomicBool,
    pub(super) recovery_lock: tokio::sync::Mutex<()>,
    pub(super) cleanup_locks: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pub(super) state: Mutex<PoolState>,
    pub(super) disconnect_tx: broadcast::Sender<String>,
    pub(super) slot_freed: Notify,
}

impl PoolInner {
    pub(super) fn notify_disconnected(&self, device_key: &str) {
        if !device_key.is_empty() {
            let _ = self.disconnect_tx.send(device_key.to_owned());
        }
    }

    /// Returns the exclusive per-NIC cleanup mutex so only one cleanup owner can execute OS
    /// disconnect/restore calls for a given NIC at a time.
    pub(super) fn cleanup_lock_for(&self, nic_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let key = nic_id.to_ascii_lowercase();
        let mut locks = self
            .cleanup_locks
            .lock()
            .expect("wifi cleanup locks poisoned");
        Arc::clone(
            locks
                .entry(key)
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    /// Reserves an eligible NIC slot under `self.state`, returning an RAII [`CleanupTicket`]
    /// immediately whenever a `StickyIdle` slot transitions into `Cleaning` for preemption or
    /// re-association.
    pub(super) fn reserve_nic_slot(
        self: &Arc<Self>,
        eligible_nic_ids: &[String],
        device_key: &str,
        ssid: &str,
    ) -> WifiResult<ReserveSlotOutcome> {
        let mut st = self.state.lock().expect("wifi pool lock poisoned");
        let uplink_hint = st.uplink_hint.clone();

        // Priority 0: if the same `device_key` is already in `StickyIdle` (stale SSID or
        // explicit new-password re-association) on an eligible NIC, clean and reconnect that slot.
        if let Some(stale_nic) = eligible_nic_ids.iter().find(|nic| {
            matches!(
                st.slots.get(nic.as_str()),
                Some(NicSlot {
                    phase: NicSlotPhase::StickyIdle { device_key: dk, .. },
                    ..
                }) if dk == device_key
            )
        }) {
            let nic = stale_nic.clone();
            let clean_gen = st.bump_gen();
            let slot = st.slots.get_mut(&nic).expect("checked");
            slot.generation = clean_gen;
            let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
            let (victim_key, victim_ssid) = match prev {
                NicSlotPhase::StickyIdle {
                    device_key: dk,
                    lease,
                    ..
                } => (dk, lease.ssid),
                _ => (device_key.to_owned(), ssid.to_owned()),
            };
            slot.phase = NicSlotPhase::Cleaning {
                device_key: victim_key.clone(),
                ssid: victim_ssid.clone(),
            };
            return Ok(ReserveSlotOutcome::PreemptCleaning {
                ticket: CleanupTicket::new(
                    Arc::clone(self),
                    nic,
                    clean_gen,
                    victim_key,
                    victim_ssid,
                ),
                emit_victim_disconnect: false,
            });
        }

        // Priority 1: any eligible NIC currently Idle (or unseen). Never picks Cleaning or
        // DirtyUncleaned NICs.
        if let Some(idle_nic) = eligible_nic_ids.iter().find(|nic| {
            st.slots
                .get(nic.as_str())
                .is_none_or(|slot| matches!(slot.phase, NicSlotPhase::Idle))
        }) {
            let nic = idle_nic.clone();
            let gen_id = st.bump_gen();
            st.slots.insert(
                nic.clone(),
                NicSlot {
                    generation: gen_id,
                    phase: NicSlotPhase::Connecting {
                        device_key: device_key.to_owned(),
                        ssid: ssid.to_owned(),
                        revoked: false,
                    },
                },
            );
            return Ok(ReserveSlotOutcome::Connecting {
                nic_id: nic,
                gen_id,
                uplink_hint,
            });
        }

        // Priority 2: least-recently-used `StickyIdle` eligible NIC.
        let lru_sticky = eligible_nic_ids
            .iter()
            .filter_map(|nic| match st.slots.get(nic.as_str()) {
                Some(NicSlot {
                    phase:
                        NicSlotPhase::StickyIdle {
                            idle_since,
                            device_key: victim_key,
                            lease,
                            ..
                        },
                    ..
                }) => Some((
                    *idle_since,
                    nic.clone(),
                    victim_key.clone(),
                    lease.ssid.clone(),
                )),
                _ => None,
            })
            .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        if let Some((_, victim_nic, victim_key, victim_ssid)) = lru_sticky {
            let clean_gen = st.bump_gen();
            st.slots.insert(
                victim_nic.clone(),
                NicSlot {
                    generation: clean_gen,
                    phase: NicSlotPhase::Cleaning {
                        device_key: victim_key.clone(),
                        ssid: victim_ssid.clone(),
                    },
                },
            );
            let emit_victim = victim_key != device_key;
            return Ok(ReserveSlotOutcome::PreemptCleaning {
                ticket: CleanupTicket::new(
                    Arc::clone(self),
                    victim_nic,
                    clean_gen,
                    victim_key,
                    victim_ssid,
                ),
                emit_victim_disconnect: emit_victim,
            });
        }

        // Priority 3: if an eligible NIC is actively finishing teardown (`Cleaning` or a revoked
        // in-flight `Connecting`), wait until cleanup completes instead of reusing early.
        let any_cleaning = eligible_nic_ids.iter().any(|nic| {
            matches!(
                st.slots.get(nic.as_str()),
                Some(NicSlot {
                    phase: NicSlotPhase::Cleaning { .. }
                        | NicSlotPhase::Connecting { revoked: true, .. },
                    ..
                })
            )
        });
        if any_cleaning {
            return Ok(ReserveSlotOutcome::WaitForCleanup);
        }

        Err(WifiError::NicBusy("所有独立无线网卡均正忙".into()))
    }

    /// Transitions `ActiveBusy` -> `StickyIdle` (spawning a one-shot idle disconnect timer) or
    /// `Cleaning` (returning an RAII [`CleanupTicket`] when the caller must run
    /// [`Self::disconnect_slot_guarded`]).
    pub(super) fn release_active_slot(
        self: &Arc<Self>,
        nic_id: &str,
        expected_gen: u64,
        link_broken: bool,
        permit_revoked: bool,
    ) -> Option<CleanupTicket> {
        let mut timer_to_spawn: Option<(String, u64, Instant)> = None;
        let mut cleanup_needed: Option<CleanupTicket> = None;

        {
            let mut st = self.state.lock().expect("wifi pool lock poisoned");
            let matches_active = st.slots.get(nic_id).is_some_and(|slot| {
                slot.generation == expected_gen
                    && matches!(slot.phase, NicSlotPhase::ActiveBusy { .. })
            });
            if !matches_active {
                return None;
            }
            let new_gen = st.bump_gen();
            let slot = st.slots.get_mut(nic_id).expect("checked above");
            let prev = std::mem::replace(&mut slot.phase, NicSlotPhase::Idle);
            slot.generation = new_gen;

            if let NicSlotPhase::ActiveBusy {
                device_key,
                lease,
                purpose,
                preserved_sticky_expiry,
                credential_revision,
            } = prev
            {
                let now = Instant::now();
                let expires_at = match purpose {
                    WifiAcquirePurpose::BackgroundPoll => preserved_sticky_expiry.unwrap_or(now),
                    WifiAcquirePurpose::PrintJob | WifiAcquirePurpose::InteractiveOp => {
                        now + self.config.idle_timeout
                    }
                };
                let permit_ok =
                    !permit_revoked && self.permit.snapshot().is_nic_eligible_at(nic_id, now);
                if link_broken || !permit_ok || expires_at <= now {
                    let ssid = lease.ssid;
                    slot.phase = NicSlotPhase::Cleaning {
                        device_key: device_key.clone(),
                        ssid: ssid.clone(),
                    };
                    cleanup_needed = Some(CleanupTicket::new(
                        Arc::clone(self),
                        nic_id.to_owned(),
                        new_gen,
                        device_key,
                        ssid,
                    ));
                } else {
                    slot.phase = NicSlotPhase::StickyIdle {
                        device_key,
                        lease,
                        idle_since: now,
                        expires_at,
                        credential_revision,
                    };
                    timer_to_spawn = Some((nic_id.to_owned(), new_gen, expires_at));
                }
            }
        }

        if let Some((nic, gen_id, expires_at)) = timer_to_spawn {
            spawn_idle_timer(self, nic, gen_id, expires_at);
        }
        cleanup_needed
    }
}

/// Arms the one-shot automatic idle disconnect timer for a newly entered `StickyIdle` slot.
fn spawn_idle_timer(
    inner: &Arc<PoolInner>,
    nic_id: String,
    expected_gen: u64,
    expires_at: Instant,
) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        let weak: Weak<PoolInner> = Arc::downgrade(inner);
        handle.spawn(async move {
            tokio::time::sleep_until(expires_at).await;
            if let Some(strong) = weak.upgrade() {
                strong.disconnect_if_sticky_gen(&nic_id, expected_gen).await;
            }
        });
    }
}
