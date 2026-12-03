//! Unified background Wi-Fi Direct coordinator for [`crate::client::PlatformClient`].
//!
//! Coordinates both periodic scans and auto-verification of selected `Candidate` printers inside
//! **one** permit-governed background controller so:
//! - At most one background Wi-Fi operation touches the secondary NIC at any time (no competing
//!   background scan and verify tasks).
//! - Every scan and verification attempt requires an active, fresh permit from the independent
//!   process-level [`crate::wifi::monitor::WifiUplinkMonitor`].
//! - Any permit revocation immediately cancels the active background task, triggers guarded
//!   cleanup, and suppresses all retries until a fresh wired permit is restored.
//! - Only explicit `AuthFailed` pauses auto-verification for `(device_key, ssid, credential_revision,
//!   credential_state)` until the password or network identity changes; transient failures (device
//!   lock busy, NIC busy, connect/DHCP timeout, generic probe error) retry with bounded
//!   exponential backoff (`5s -> 10s -> 20s -> 40s -> 80s -> 160s -> 300s` cap).

use crate::{
    client::ws_helpers::diff_wireless_devices,
    session::{AutoVerifyOutcome, DeviceManager},
    state::unix_now,
    wifi::permit::WifiPermitSnapshot,
};
use lp_agent_proto::{
    AgentCapabilities, AgentDeviceEvent, DeviceEventKind, Envelope, IdentificationConfidence,
    MessageBody, ReportedDevice, TransportKind, WifiCredentialState, WifiDirectHostStatus,
    WifiScanRequest,
};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::Instant,
};

const CANCEL_WAIT_BUDGET: Duration = Duration::from_millis(200);

/// Initial exponential-backoff interval after a transient auto-verify failure (5 seconds).
pub const DEFAULT_AUTO_VERIFY_BACKOFF_BASE: Duration = Duration::from_secs(5);
/// Maximum exponential-backoff interval between transient auto-verify retries (300 seconds / 5 min).
pub const DEFAULT_AUTO_VERIFY_BACKOFF_CAP: Duration = Duration::from_secs(300);

/// Computes bounded exponential backoff for `failures` (`>= 1`):
/// `min(base * 2^(failures - 1), cap)`.
///
/// With defaults (`base = 5s`, `cap = 300s`), consecutive transient failures wait:
/// `5s -> 10s -> 20s -> 40s -> 80s -> 160s -> 300s` (capped at `300s`).
pub fn auto_verify_backoff_delay(failures: u32, base: Duration, cap: Duration) -> Duration {
    let shift = failures.saturating_sub(1).min(30);
    let factor = 1u32 << shift;
    base.saturating_mul(factor).min(cap)
}

type VerifyIdentityStamp = (String, String, u64, WifiCredentialState);

#[derive(Debug, Clone)]
struct VerifyBackoffState {
    ssid: String,
    credential_revision: u64,
    failures: u32,
    next_retry_at: Instant,
}

/// Returns `true` when Wi-Fi Direct is currently shut off by the host uplink gate (pure wireless
/// uplink or unknown uplink medium).
pub(super) fn is_wifi_uplink_disabled(status: Option<WifiDirectHostStatus>) -> bool {
    matches!(
        status,
        Some(WifiDirectHostStatus::WirelessUplinkDisabled | WifiDirectHostStatus::UplinkUnknown)
    )
}

/// Waits for the next permit snapshot update from the independent process-level uplink monitor.
pub(super) async fn wait_wifi_permit_change(
    rx: &mut Option<watch::Receiver<WifiPermitSnapshot>>,
) -> bool {
    let Some(channel) = rx.as_mut() else {
        return std::future::pending().await;
    };
    channel.changed().await.is_ok()
}

/// Waits until `deadline` if `Some`, or stays pending forever when `None`.
pub(super) async fn wait_optional_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Completion event emitted by [`WifiBackgroundController`].
pub(crate) enum BgWifiEvent {
    ScanFinished,
    Verified(Box<ReportedDevice>),
    VerifyBatchFinished,
}

enum VerifyItemAction {
    Confirmed,
    AuthFailed,
    RetryableFailure,
    PermitRevoked,
    Ineligible,
}

enum InternalBgMsg {
    ScanDone {
        task_id: u64,
    },
    VerifyItem {
        task_id: u64,
        stamp: VerifyIdentityStamp,
        action: VerifyItemAction,
        updated: Option<Box<ReportedDevice>>,
    },
    VerifyFinished {
        task_id: u64,
    },
}

/// Single unified background Wi-Fi Direct controller managing both scans and selected-candidate
/// auto-verification under the authoritative revocable permit.
pub(crate) struct WifiBackgroundController {
    next_task_id: u64,
    active_task_id: u64,
    in_flight: Option<(u64, JoinHandle<()>)>,
    permit_was_active: bool,
    backoff_base: Duration,
    backoff_cap: Duration,
    auth_failed_paused: HashSet<VerifyIdentityStamp>,
    retry_backoff: HashMap<String, VerifyBackoffState>,
    tx: mpsc::UnboundedSender<InternalBgMsg>,
    rx: mpsc::UnboundedReceiver<InternalBgMsg>,
}

impl WifiBackgroundController {
    pub(crate) fn new(initial_permit_active: bool) -> Self {
        Self::with_backoff(
            initial_permit_active,
            DEFAULT_AUTO_VERIFY_BACKOFF_BASE,
            DEFAULT_AUTO_VERIFY_BACKOFF_CAP,
        )
    }

    pub(crate) fn with_backoff(
        initial_permit_active: bool,
        backoff_base: Duration,
        backoff_cap: Duration,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            next_task_id: 1,
            active_task_id: 0,
            in_flight: None,
            permit_was_active: initial_permit_active,
            backoff_base,
            backoff_cap,
            auth_failed_paused: HashSet::new(),
            retry_backoff: HashMap::new(),
            tx,
            rx,
        }
    }

    fn alloc_task_id(&mut self) -> u64 {
        let id = self.next_task_id;
        self.next_task_id = self.next_task_id.wrapping_add(1).max(1);
        self.active_task_id = id;
        id
    }

    /// Returns `true` when a background scan or verification task is currently executing.
    pub(crate) fn is_busy(&self) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|(_, handle)| !handle.is_finished())
    }

    /// Computes the eligibility stamp for `dev` when it can currently run background
    /// auto-verification; returns `None` when offline, confirmed, unselected, paused on
    /// `AuthFailed`, missing a model, or lacking a usable credential.
    fn eligible_verify_stamp(
        &self,
        manager: &DeviceManager,
        key: &str,
        dev: &ReportedDevice,
    ) -> Option<VerifyIdentityStamp> {
        let needs_bssid_verify = manager.has_pending_bssid_candidates(key);
        if dev.transport != TransportKind::WifiDirect
            || (!dev.online && !needs_bssid_verify)
            || (dev.identification_confidence != IdentificationConfidence::Candidate
                && !needs_bssid_verify)
            || dev.model.is_none()
            || !manager.is_device_selected(TransportKind::WifiDirect, key)
        {
            return None;
        }
        let meta = dev.wifi_direct.as_ref()?;
        if !matches!(
            meta.credential_state,
            WifiCredentialState::Configured
                | WifiCredentialState::NotRequired
                | WifiCredentialState::FactoryDefaultAvailable
        ) {
            return None;
        }
        let cred_rev = manager.wifi_pool().credential_revision(key);
        let stamp = (
            key.to_owned(),
            meta.ssid.clone(),
            cred_rev,
            meta.credential_state,
        );
        if self.auth_failed_paused.contains(&stamp) {
            return None;
        }
        Some(stamp)
    }

    /// Removes stale retry-backoff timers for devices that are no longer present, went offline,
    /// became `Confirmed`, lost eligibility, or changed SSID / credential revision.
    pub(crate) fn prune_retry_backoff(
        &mut self,
        manager: &DeviceManager,
        known_wireless: &HashMap<(TransportKind, String), ReportedDevice>,
    ) {
        if self.retry_backoff.is_empty() {
            return;
        }
        if !manager.has_wifi_direct() || !manager.is_selection_enforced() {
            self.retry_backoff.clear();
            return;
        }
        let mut stale_keys = Vec::new();
        for (key, backoff) in &self.retry_backoff {
            let still_valid = known_wireless
                .get(&(TransportKind::WifiDirect, key.clone()))
                .and_then(|dev| self.eligible_verify_stamp(manager, key, dev))
                .is_some_and(|(_, ssid, cred_rev, _)| {
                    backoff.ssid == ssid && backoff.credential_revision == cred_rev
                });
            if !still_valid {
                stale_keys.push(key.clone());
            }
        }
        for key in stale_keys {
            self.retry_backoff.remove(&key);
        }
    }

    /// Earliest pending exponential-backoff retry deadline when idle and the permit is active
    /// (test-only raw view; production code must call [`Self::next_retry_deadline_for`] so stale
    /// retry timers are always pruned first).
    #[cfg(test)]
    pub(crate) fn next_retry_deadline(&self) -> Option<Instant> {
        if self.is_busy() || !self.permit_was_active {
            return None;
        }
        self.retry_backoff.values().map(|s| s.next_retry_at).min()
    }

    /// Prunes ineligible/offline/confirmed retry entries and returns the earliest pending retry
    /// deadline only for candidates that can actually execute right now.
    pub(crate) fn next_retry_deadline_for(
        &mut self,
        manager: &DeviceManager,
        known_wireless: &HashMap<(TransportKind, String), ReportedDevice>,
    ) -> Option<Instant> {
        self.prune_retry_backoff(manager, known_wireless);
        if self.is_busy()
            || !self.permit_was_active
            || !manager
                .wifi_pool()
                .permit_snapshot()
                .is_active_at(Instant::now())
        {
            return None;
        }
        self.retry_backoff.values().map(|s| s.next_retry_at).min()
    }

    /// Triggers a bounded background Wi-Fi scan when no background operation is running and the
    /// authoritative permit is active and in `Ready` state.
    pub(crate) fn trigger_scan(&mut self, manager: DeviceManager) -> bool {
        if self.is_busy() || !manager.should_run_bg_wifi_scan() {
            return false;
        }
        let snap = manager.wifi_pool().permit_snapshot();
        if !snap.is_active_at(Instant::now()) || snap.host_status != WifiDirectHostStatus::Ready {
            return false;
        }
        let task_id = self.alloc_task_id();
        let tx = self.tx.clone();
        let handle = tokio::spawn(async move {
            let _ = manager
                .wifi_scan(&WifiScanRequest {
                    include_unrecognized: false,
                })
                .await;
            let _ = tx.send(InternalBgMsg::ScanDone { task_id });
        });
        self.in_flight = Some((task_id, handle));
        true
    }

    /// Triggers sequential background auto-verification for eligible selected Wi-Fi Direct
    /// `Candidate` devices when no background operation is running and the permit is active.
    ///
    /// - Pauses a candidate ONLY after an explicit `AuthFailed` until its password (`cred_rev` or
    ///   `credential_state`) or SSID changes.
    /// - Retries transient failures (busy lock, timeout, generic probe error) once their bounded
    ///   exponential backoff deadline elapses.
    /// - Never retries while the permit is inactive/revoked.
    pub(crate) fn trigger_verify_from_known(
        &mut self,
        manager: DeviceManager,
        known_wireless: &HashMap<(TransportKind, String), ReportedDevice>,
    ) -> bool {
        self.prune_retry_backoff(&manager, known_wireless);
        if !manager.has_wifi_direct() || !manager.is_selection_enforced() || self.is_busy() {
            return false;
        }
        let now = Instant::now();
        if !manager.wifi_pool().permit_snapshot().is_active_at(now) {
            return false;
        }

        let mut candidates: Vec<(String, VerifyIdentityStamp)> = Vec::new();
        for ((tr, key), dev) in known_wireless {
            if *tr != TransportKind::WifiDirect {
                continue;
            }
            let Some(stamp) = self.eligible_verify_stamp(&manager, key, dev) else {
                continue;
            };
            if let Some(backoff) = self.retry_backoff.get(key) {
                if backoff.ssid == stamp.1 && backoff.credential_revision == stamp.2 {
                    if now < backoff.next_retry_at {
                        continue;
                    }
                } else {
                    self.retry_backoff.remove(key);
                }
            }
            candidates.push((key.clone(), stamp));
        }
        if candidates.is_empty() {
            return false;
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0));

        let task_id = self.alloc_task_id();
        let tx = self.tx.clone();
        let handle = tokio::spawn(async move {
            for (key, stamp) in candidates {
                if !manager
                    .wifi_pool()
                    .permit_snapshot()
                    .is_active_at(Instant::now())
                {
                    let _ = tx.send(InternalBgMsg::VerifyItem {
                        task_id,
                        stamp,
                        action: VerifyItemAction::PermitRevoked,
                        updated: None,
                    });
                    break;
                }
                match manager.auto_verify_selected_wifi_candidate(&key).await {
                    AutoVerifyOutcome::Confirmed(dev) => {
                        let _ = tx.send(InternalBgMsg::VerifyItem {
                            task_id,
                            stamp,
                            action: VerifyItemAction::Confirmed,
                            updated: Some(Box::new(dev)),
                        });
                    }
                    AutoVerifyOutcome::AuthFailed(dev) => {
                        let _ = tx.send(InternalBgMsg::VerifyItem {
                            task_id,
                            stamp,
                            action: VerifyItemAction::AuthFailed,
                            updated: Some(Box::new(dev)),
                        });
                    }
                    AutoVerifyOutcome::RetryableFailure => {
                        let _ = tx.send(InternalBgMsg::VerifyItem {
                            task_id,
                            stamp,
                            action: VerifyItemAction::RetryableFailure,
                            updated: None,
                        });
                    }
                    AutoVerifyOutcome::Ineligible => {
                        let _ = tx.send(InternalBgMsg::VerifyItem {
                            task_id,
                            stamp,
                            action: VerifyItemAction::Ineligible,
                            updated: None,
                        });
                    }
                    AutoVerifyOutcome::PermitRevoked => {
                        let _ = tx.send(InternalBgMsg::VerifyItem {
                            task_id,
                            stamp,
                            action: VerifyItemAction::PermitRevoked,
                            updated: None,
                        });
                        break;
                    }
                }
            }
            let _ = tx.send(InternalBgMsg::VerifyFinished { task_id });
        });
        self.in_flight = Some((task_id, handle));
        true
    }

    /// Receives the next scan or verification completion event.
    pub(crate) async fn recv(&mut self) -> Option<BgWifiEvent> {
        loop {
            let msg = self.rx.recv().await?;
            match msg {
                InternalBgMsg::ScanDone { task_id } => {
                    if task_id != self.active_task_id {
                        continue;
                    }
                    self.clear_handle_for(task_id);
                    return Some(BgWifiEvent::ScanFinished);
                }
                InternalBgMsg::VerifyItem {
                    task_id,
                    stamp,
                    action,
                    updated,
                } => {
                    if task_id != self.active_task_id {
                        continue;
                    }
                    self.record_verify_outcome(stamp, action);
                    if let Some(dev) = updated {
                        return Some(BgWifiEvent::Verified(dev));
                    }
                }
                InternalBgMsg::VerifyFinished { task_id } => {
                    if task_id != self.active_task_id {
                        continue;
                    }
                    self.clear_handle_for(task_id);
                    return Some(BgWifiEvent::VerifyBatchFinished);
                }
            }
        }
    }

    fn record_verify_outcome(&mut self, stamp: VerifyIdentityStamp, action: VerifyItemAction) {
        let (key, ssid, cred_rev, _) = stamp.clone();
        match action {
            VerifyItemAction::Confirmed => {
                self.retry_backoff.remove(&key);
                self.auth_failed_paused.retain(|(k, _, _, _)| k != &key);
            }
            VerifyItemAction::AuthFailed => {
                self.retry_backoff.remove(&key);
                self.auth_failed_paused.insert(stamp);
            }
            VerifyItemAction::RetryableFailure => {
                let failures = match self.retry_backoff.get(&key) {
                    Some(prev) if prev.ssid == ssid && prev.credential_revision == cred_rev => {
                        prev.failures.saturating_add(1)
                    }
                    _ => 1,
                };
                let delay =
                    auto_verify_backoff_delay(failures, self.backoff_base, self.backoff_cap);
                self.retry_backoff.insert(
                    key,
                    VerifyBackoffState {
                        ssid,
                        credential_revision: cred_rev,
                        failures,
                        next_retry_at: Instant::now() + delay,
                    },
                );
            }
            VerifyItemAction::Ineligible => {
                self.retry_backoff.remove(&key);
            }
            VerifyItemAction::PermitRevoked => {}
        }
    }

    /// Aborts any active background scan or verification task and briefly awaits cancellation so
    /// RAII slot revert guards run cleanly before guarded NIC teardown.
    pub(crate) async fn cancel_all(&mut self) {
        self.active_task_id = 0;
        if let Some((_, handle)) = self.in_flight.take() {
            handle.abort();
            let _ = tokio::time::timeout(CANCEL_WAIT_BUDGET, handle).await;
        }
        while self.rx.try_recv().is_ok() {}
    }

    /// Reacts to an authoritative permit snapshot update from the independent uplink monitor
    /// without blocking on Bluetooth/BLE enumeration or re-running `inspect_host()`.
    pub(crate) async fn reconcile_permit_update(
        &mut self,
        manager: &DeviceManager,
        last_sent_caps: &mut AgentCapabilities,
        known_wireless: &mut HashMap<(TransportKind, String), ReportedDevice>,
        out_tx: &mpsc::UnboundedSender<Envelope>,
    ) {
        let now = Instant::now();
        let snap = manager.wifi_pool().permit_snapshot();
        let now_active = snap.is_active_at(now);
        let was_active = self.permit_was_active;
        self.permit_was_active = now_active;

        let (new_caps, _) = manager.refresh_capabilities_from_permit();

        if !now_active {
            self.cancel_all().await;
            let _ = manager.wifi_pool().retry_dirty_cleanups_now().await;
        }

        if new_caps != *last_sent_caps {
            *last_sent_caps = new_caps.clone();
            let _ = out_tx.send(Envelope::new(
                None,
                unix_now(),
                MessageBody::AgentCapabilities(new_caps),
            ));

            // Update only Wi-Fi Direct device visibility without touching BT/BLE backends.
            let mut updated_wireless: HashMap<(TransportKind, String), ReportedDevice> =
                known_wireless
                    .iter()
                    .filter(|((transport, _), _)| *transport != TransportKind::WifiDirect)
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
            let wifi_devs = manager.list_wifi_devices_from_permit();
            for rep in manager.filter_reported_devices(wifi_devs) {
                updated_wireless.insert((rep.transport, rep.device_key.clone()), rep);
            }
            for ev in diff_wireless_devices(known_wireless, &updated_wireless) {
                let _ = out_tx.send(Envelope::new(
                    None,
                    unix_now(),
                    MessageBody::AgentDeviceEvent(ev),
                ));
            }
            *known_wireless = updated_wireless;
        }
        self.prune_retry_backoff(manager, known_wireless);

        if !was_active && now_active {
            // Reset transient retry backoffs when wired connectivity returns (keep AuthFailed
            // pauses until password or network identity changes).
            self.retry_backoff.clear();
            if manager.should_run_bg_wifi_scan() {
                if last_sent_caps.wifi_direct_status == Some(WifiDirectHostStatus::Ready) {
                    self.trigger_scan(manager.clone());
                } else {
                    self.trigger_verify_from_known(manager.clone(), known_wireless);
                }
            }
        }
    }

    pub(super) fn to_update_event(dev: ReportedDevice) -> AgentDeviceEvent {
        AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: dev.device_key.clone(),
            transport: TransportKind::WifiDirect,
            device: Some(dev),
        }
    }

    fn clear_handle_for(&mut self, task_id: u64) {
        if self
            .in_flight
            .as_ref()
            .is_some_and(|(id, _)| *id == task_id)
        {
            self.in_flight = None;
        }
    }
}

impl Drop for WifiBackgroundController {
    fn drop(&mut self) {
        if let Some((_, handle)) = self.in_flight.take() {
            handle.abort();
        }
    }
}
