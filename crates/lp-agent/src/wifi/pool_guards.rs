//! RAII guards for [`crate::wifi::pool::WifiConnectionPool`]:
//! - [`CleanupTicket`]: linear-style RAII token owning one NIC's `Cleaning` state; dropping it
//!   without calling [`CleanupTicket::complete_clean`] automatically reverts `Cleaning` back to
//!   `DirtyUncleaned` (retryable) so cancellation can never strand a NIC in `Cleaning`.
//! - [`SlotRevertGuard`]: cancel-safe guard for in-flight `Scanning` and `Connecting` futures.
//! - [`WifiLeaseGuard`]: RAII lease guard holding exclusive access to one associated secondary NIC.

use super::state::{NicSlotPhase, PoolInner};
use crate::wifi::{
    WifiLease, WifiResult,
    permit::{AgentSecondaryLinkRecord, WifiPermitLease},
    pool::PoolWriteCap,
    uplink::format_wifi_adapter_id,
};
use std::sync::Arc;

/// Exclusive RAII ticket representing one NIC currently in `NicSlotPhase::Cleaning`.
///
/// Can ONLY be constructed inside `crate::wifi::pool` when transitioning a slot into `Cleaning`.
/// Dropping an unconsumed ticket (e.g. due to task cancellation or panic) reverts that slot to
/// `DirtyUncleaned` and wakes waiting callers so it remains retryable.
pub(super) struct CleanupTicket {
    inner: Arc<PoolInner>,
    nic_id: String,
    clean_gen: u64,
    device_key: String,
    ssid: String,
    record: Option<AgentSecondaryLinkRecord>,
    armed: bool,
}

impl CleanupTicket {
    pub(super) fn new(
        inner: Arc<PoolInner>,
        nic_id: String,
        clean_gen: u64,
        device_key: String,
        ssid: String,
    ) -> Self {
        let record = AgentSecondaryLinkRecord::new(
            nic_id.clone(),
            device_key.clone(),
            ssid.clone(),
            clean_gen,
            PoolWriteCap::mint(),
        )
        .ok();
        Self {
            inner,
            nic_id,
            clean_gen,
            device_key,
            ssid,
            record,
            armed: true,
        }
    }

    pub(super) fn nic_id(&self) -> &str {
        &self.nic_id
    }

    pub(super) fn device_key(&self) -> &str {
        &self.device_key
    }

    pub(super) fn secondary_link_record(&self) -> Option<&AgentSecondaryLinkRecord> {
        self.record.as_ref()
    }

    /// Transitions `Cleaning -> Idle` (if still at `clean_gen`) and disarms the drop revert.
    pub(super) fn complete_clean(mut self) -> bool {
        self.armed = false;
        let reset = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            st.reset_slot_if_gen(&self.nic_id, self.clean_gen)
        };
        self.inner.slot_freed.notify_waiters();
        reset
    }

    /// Transitions `Cleaning -> DirtyUncleaned` (if still at `clean_gen`) and disarms the drop
    /// revert.
    pub(super) fn complete_dirty(mut self) -> bool {
        self.armed = false;
        let marked = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            st.mark_dirty_if_gen(
                &self.nic_id,
                self.clean_gen,
                self.device_key.clone(),
                self.ssid.clone(),
            )
        };
        self.inner.slot_freed.notify_waiters();
        marked
    }
}

impl Drop for CleanupTicket {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        let marked = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            st.mark_dirty_if_gen(
                &self.nic_id,
                self.clean_gen,
                self.device_key.clone(),
                self.ssid.clone(),
            )
        };
        if marked {
            self.inner.slot_freed.notify_waiters();
        }
    }
}

/// Cancel-safe guard for in-flight scan/connect futures:
/// - For `Scanning`: resets `Scanning -> Idle` on drop.
/// - For `Connecting`: marks `DirtyUncleaned` (NEVER `Idle`!) and schedules async guarded cleanup
///   so a cancelled connect can never leave a dirty NIC marked reusable.
pub(super) struct SlotRevertGuard {
    inner: Arc<PoolInner>,
    nic_id: String,
    expected_gen: u64,
    is_scan: bool,
    armed: bool,
}

impl SlotRevertGuard {
    pub(super) fn new_scan(inner: Arc<PoolInner>, nic_id: String, expected_gen: u64) -> Self {
        Self {
            inner,
            nic_id,
            expected_gen,
            is_scan: true,
            armed: true,
        }
    }

    pub(super) fn new_connect(inner: Arc<PoolInner>, nic_id: String, expected_gen: u64) -> Self {
        Self {
            inner,
            nic_id,
            expected_gen,
            is_scan: false,
            armed: true,
        }
    }

    pub(super) fn defuse(&mut self) {
        self.armed = false;
    }
}

impl Drop for SlotRevertGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if self.is_scan {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            if st.reset_slot_if_gen(&self.nic_id, self.expected_gen) {
                drop(st);
                self.inner.slot_freed.notify_waiters();
            }
            return;
        }

        let moved_dirty = {
            let mut st = self.inner.state.lock().expect("wifi pool lock poisoned");
            let info = st.slots.get(&self.nic_id).and_then(|slot| {
                (slot.generation == self.expected_gen).then(|| match &slot.phase {
                    NicSlotPhase::Connecting {
                        device_key, ssid, ..
                    }
                    | NicSlotPhase::Cleaning { device_key, ssid } => {
                        (device_key.clone(), ssid.clone())
                    }
                    _ => (String::new(), String::new()),
                })
            });
            if let Some((dk, ssid)) = info {
                st.mark_dirty_if_gen(&self.nic_id, self.expected_gen, dk, ssid)
            } else {
                false
            }
        };
        if moved_dirty {
            self.inner.slot_freed.notify_waiters();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let inner = Arc::clone(&self.inner);
                handle.spawn(async move {
                    let _ = inner.retry_dirty_cleanups().await;
                });
            }
        }
    }
}

/// RAII lease guard holding exclusive access to one secondary Wi-Fi NIC associated with a printer
/// plus its revocable [`WifiPermitLease`].
pub struct WifiLeaseGuard {
    pub(super) inner: Arc<PoolInner>,
    pub(super) nic_id: String,
    pub(super) generation: u64,
    pub(super) device_key: String,
    pub(super) lease: WifiLease,
    pub(super) permit: WifiPermitLease,
    pub(super) link_broken: bool,
    pub(super) released: bool,
}

impl WifiLeaseGuard {
    /// Returns the active bound network coordinates for this connection.
    pub fn lease(&self) -> &WifiLease {
        &self.lease
    }

    /// Returns the revocable [`WifiPermitLease`] gating every device I/O operation on this lease.
    pub fn permit(&self) -> &WifiPermitLease {
        &self.permit
    }

    /// Verifies synchronously that the permit backing this lease is still fresh and unrevoked.
    pub fn check_permit(&self) -> WifiResult<()> {
        self.permit.check()
    }

    /// Returns the underlying secondary NIC identifier (for example `"wlan1"`).
    pub fn nic_id(&self) -> &str {
        &self.nic_id
    }

    /// Returns the canonical `agent-ws/v1` adapter identifier (`"wifi:<nic_id>"`).
    pub fn adapter_id(&self) -> String {
        format_wifi_adapter_id(&self.nic_id)
    }

    /// Returns the `device_key` currently associated on this NIC.
    pub fn device_key(&self) -> &str {
        &self.device_key
    }

    /// Marks the link as broken (for example mid-print Wi-Fi drop, verification teardown, or
    /// diagnostic test-connect cleanup) so releasing this guard disconnects and restores the NIC
    /// immediately instead of keeping it sticky.
    pub fn mark_link_broken(&mut self) {
        self.link_broken = true;
    }

    /// Explicitly releases the guard and returns the result of any required immediate disconnect
    /// (for example when `mark_link_broken()` was called or the permit was revoked).
    pub async fn finish_checked(mut self) -> WifiResult<()> {
        self.released = true;
        let cleanup = self.inner.release_active_slot(
            &self.nic_id,
            self.generation,
            self.link_broken,
            self.permit.is_revoked(),
        );
        if let Some(ticket) = cleanup {
            return self.inner.disconnect_slot_guarded(ticket, true).await;
        }
        Ok(())
    }

    /// Explicitly releases the guard, transitioning to `StickyIdle` (and arming the idle timer) or
    /// awaiting guarded disconnect when needed.
    pub async fn finish(self) {
        let _ = self.finish_checked().await;
    }
}

impl Drop for WifiLeaseGuard {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        let cleanup = self.inner.release_active_slot(
            &self.nic_id,
            self.generation,
            self.link_broken,
            self.permit.is_revoked(),
        );
        if let Some(ticket) = cleanup
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            let inner = Arc::clone(&self.inner);
            handle.spawn(async move {
                let _ = inner.disconnect_slot_guarded(ticket, true).await;
            });
        }
    }
}
