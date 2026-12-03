//! Sealed write-permit tokens, cancellation propagation, and secondary-link proof records issued
//! exclusively by [`crate::wifi::permit::WifiPermitAuthority`] under [`PoolWriteCap`].

use crate::wifi::{WifiError, WifiResult, permit::WifiPermitSnapshot, pool::PoolWriteCap};
use std::{
    collections::BTreeSet,
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, watch},
    time::{Instant, sleep_until},
};

mod sealed {
    pub trait Sealed {}
}

/// Sealed trait implemented ONLY by pool-minted Wi-Fi write permits ([`WifiPermitLease`],
/// [`WifiCleanupPermit`], [`WifiRecoveryPermit`]).
///
/// Every OS NIC mutation wrapper (Linux D-Bus / Windows `wlanapi` & `iphlpapi`) requires a
/// `&dyn WifiWritePermit` and checks [`WifiWritePermit::check`] immediately before each syscall.
pub trait WifiWritePermit: sealed::Sealed + Send + Sync {
    /// Synchronously verifies that this permit is still uncancelled, unexpired, same-generation,
    /// and valid for its bound operation / NIC.
    fn check(&self) -> WifiResult<()>;

    /// Returns the permit generation captured when this token was minted.
    fn generation(&self) -> u64;

    /// Returns the platform peer epoch under which this permit's evidence was established.
    fn peer_epoch(&self) -> u64;

    /// Returns `true` when the owning async task cancelled/dropped its cancellation guard.
    fn is_cancelled(&self) -> bool;

    /// Returns the bound NIC ID, if this permit is pinned to a specific secondary adapter.
    fn nic_id(&self) -> Option<&str>;
}

#[derive(Clone, Default)]
pub(super) struct CancelToken {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl CancelToken {
    pub(super) fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(Notify::new()),
        }
    }

    pub(super) fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::AcqRel) {
            self.notify.notify_waiters();
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(super) async fn cancelled(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// RAII cancellation guard returned by `with_cancel_on_drop()`.
///
/// Dropping this guard (for example when an async future is cancelled by `tokio::select!`,
/// timeout, or task abort) immediately marks the derived permit cancelled so any worker thread
/// running inside `spawn_blocking` fails its next `permit.check()` before issuing another OS call.
pub struct CancelOnDrop {
    token: CancelToken,
    armed: bool,
}

impl CancelOnDrop {
    pub(super) fn new(token: CancelToken) -> Self {
        Self { token, armed: true }
    }

    /// Explicitly marks the operation completed cleanly without cancelling (optional; dropping
    /// after the worker has finished is also harmless).
    pub fn defuse(&mut self) {
        self.armed = false;
    }

    /// Immediately triggers cancellation without waiting for drop.
    pub fn cancel_now(&mut self) {
        self.armed = false;
        self.token.cancel();
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.token.cancel();
        }
    }
}

/// Positive proof record that an adapter's current secondary SoftAP association (or in-flight
/// setup/dirty state) was created by this agent's [`crate::wifi::pool::WifiConnectionPool`].
///
/// Fields are private and the constructor requires [`PoolWriteCap`], so no code outside the pool
/// can fabricate cleanup authorization for an arbitrary NIC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSecondaryLinkRecord {
    nic_id: String,
    device_key: String,
    ssid: String,
    slot_generation: u64,
}

impl AgentSecondaryLinkRecord {
    pub(crate) fn new(
        nic_id: String,
        device_key: String,
        ssid: String,
        slot_generation: u64,
        _cap: PoolWriteCap,
    ) -> WifiResult<Self> {
        Self::new_inner(nic_id, device_key, ssid, slot_generation)
    }

    #[cfg(test)]
    pub(super) fn new_for_tests(
        nic_id: String,
        device_key: String,
        ssid: String,
        slot_generation: u64,
    ) -> WifiResult<Self> {
        Self::new_inner(nic_id, device_key, ssid, slot_generation)
    }

    fn new_inner(
        nic_id: String,
        device_key: String,
        ssid: String,
        slot_generation: u64,
    ) -> WifiResult<Self> {
        if nic_id.trim().is_empty() || (device_key.trim().is_empty() && ssid.trim().is_empty()) {
            return Err(WifiError::PermissionDenied(
                "缺少代理建立副连接的正向记录，拒绝断开网卡".into(),
            ));
        }
        Ok(Self {
            nic_id,
            device_key,
            ssid,
            slot_generation,
        })
    }

    pub fn nic_id(&self) -> &str {
        &self.nic_id
    }

    pub fn device_key(&self) -> &str {
        &self.device_key
    }

    pub fn ssid(&self) -> &str {
        &self.ssid
    }

    pub fn slot_generation(&self) -> u64 {
        self.slot_generation
    }
}

fn check_cancel_tokens(tokens: &[CancelToken]) -> WifiResult<()> {
    if tokens.iter().any(CancelToken::is_cancelled) {
        return Err(WifiError::Disconnected(
            "无线直连操作已取消，已中止后续网卡写入".into(),
        ));
    }
    Ok(())
}

async fn wait_any_cancel(tokens: &[CancelToken]) {
    if tokens.is_empty() {
        std::future::pending::<()>().await;
        return;
    }
    if tokens.iter().any(CancelToken::is_cancelled) {
        return;
    }
    if tokens.len() == 1 {
        tokens[0].cancelled().await;
        return;
    }
    let last = &tokens[tokens.len() - 1];
    let prev = &tokens[tokens.len() - 2];
    tokio::select! {
        () = last.cancelled() => {}
        () = prev.cancelled() => {}
    }
}

/// Cheaply cloneable, revocable active-operation permit checked before and during every Wi-Fi
/// Direct scan, connect, and device socket I/O operation.
#[derive(Clone)]
pub struct WifiPermitLease {
    pub(super) rx: watch::Receiver<WifiPermitSnapshot>,
    pub(super) generation: u64,
    pub(super) peer_epoch: u64,
    pub(super) live_peer_epoch: Arc<AtomicU64>,
    pub(super) nic_id: Option<String>,
    pub(super) cancel_tokens: Vec<CancelToken>,
    #[cfg(test)]
    pub(super) _test_keepalive: Option<Arc<crate::wifi::permit::WifiPermitAuthority>>,
}

impl sealed::Sealed for WifiPermitLease {}

impl WifiWritePermit for WifiPermitLease {
    fn check(&self) -> WifiResult<()> {
        WifiPermitLease::check(self)
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn peer_epoch(&self) -> u64 {
        self.peer_epoch
    }

    fn is_cancelled(&self) -> bool {
        self.cancel_tokens.iter().any(CancelToken::is_cancelled)
    }

    fn nic_id(&self) -> Option<&str> {
        self.nic_id.as_deref()
    }
}

impl WifiPermitLease {
    /// Returns the permit generation captured when this handle was issued.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the platform peer epoch captured when this handle was issued.
    pub fn peer_epoch(&self) -> u64 {
        self.peer_epoch
    }

    /// Returns the NIC ID this handle is pinned to, if any.
    pub fn nic_id(&self) -> Option<&str> {
        self.nic_id.as_deref()
    }

    /// Derives a child permit linked to a [`CancelOnDrop`] guard so cancelling/dropping the outer
    /// future immediately invalidates this child permit inside blocking worker threads.
    pub fn with_cancel_on_drop(&self) -> (Self, CancelOnDrop) {
        let token = CancelToken::new();
        let mut child = self.clone();
        child.cancel_tokens.push(token.clone());
        (child, CancelOnDrop::new(token))
    }

    /// Synchronously checks whether this permit handle is still uncancelled, active, fresh,
    /// same-peer-epoch, same-generation, and (if bound to a NIC) that the specific NIC is eligible
    /// and unprotected.
    pub fn check(&self) -> WifiResult<()> {
        check_cancel_tokens(&self.cancel_tokens)?;
        let current_epoch = self.live_peer_epoch.load(Ordering::Acquire);
        if current_epoch != self.peer_epoch {
            return Err(WifiError::UplinkUnknown);
        }
        let now = Instant::now();
        let snap = self.rx.borrow();
        if !snap.matches_peer_epoch(self.peer_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if !snap.is_active_at(now) {
            return Err(snap.blocking_error_at(now));
        }
        if snap.generation != self.generation {
            return Err(snap
                .revoked_reason
                .clone()
                .unwrap_or_else(|| WifiError::Disconnected("无线直连许可已撤销或已更新".into())));
        }
        if let Some(ref nic) = self.nic_id {
            if snap.is_nic_protected(nic) {
                return Err(WifiError::PermissionDenied(
                    "无线网卡已变为受保护上行网卡，已中止操作".into(),
                ));
            }
            if !snap.is_nic_eligible_at(nic, now) {
                return Err(WifiError::NoDedicatedNic);
            }
        }
        Ok(())
    }

    /// Returns `true` when this permit handle is no longer valid (cancelled, revoked, superseded,
    /// or expired).
    pub fn is_revoked(&self) -> bool {
        self.check().is_err()
    }

    /// Completes immediately as soon as this permit handle becomes cancelled, revoked, superseded,
    /// or its underlying evidence TTL expires.
    pub async fn wait_revoked(&self) -> WifiError {
        let mut rx = self.rx.clone();
        loop {
            if let Err(err) = self.check() {
                return err;
            }
            let expires_at = rx.borrow().expires_at;
            match expires_at {
                Some(deadline) => {
                    tokio::select! {
                        () = wait_any_cancel(&self.cancel_tokens) => {
                            if let Err(err) = self.check() {
                                return err;
                            }
                        }
                        changed = rx.changed() => {
                            if changed.is_err() {
                                return WifiError::Disconnected("无线直连许可通道已关闭".into());
                            }
                        }
                        _ = sleep_until(deadline) => {}
                    }
                }
                None => {
                    return self.check().err().unwrap_or(WifiError::UplinkUnknown);
                }
            }
        }
    }

    /// Runs `fut` strictly gated by this permit: checks before starting, cancels immediately if
    /// the permit is revoked or expires mid-flight, and re-verifies before returning `Ok`.
    pub async fn run_guarded<F, T>(&self, fut: F) -> WifiResult<T>
    where
        F: Future<Output = WifiResult<T>>,
    {
        self.check()?;
        tokio::select! {
            biased;
            err = self.wait_revoked() => Err(err),
            res = fut => {
                self.check()?;
                res
            }
        }
    }

    /// Sleeps for `duration` unless the permit is revoked or expires first.
    pub async fn sleep_guarded(&self, duration: Duration) -> WifiResult<()> {
        self.check()?;
        tokio::select! {
            biased;
            err = self.wait_revoked() => Err(err),
            _ = tokio::time::sleep(duration) => self.check(),
        }
    }

    /// Creates a permanently-valid test-only permit handle for low-level socket and pure-logic
    /// unit tests that do not instantiate a full [`crate::wifi::pool::WifiConnectionPool`].
    #[cfg(test)]
    pub fn always_valid_for_unit_tests(nic_id: &str) -> Self {
        use crate::wifi::{
            PrimaryUplinkKind,
            permit::{WifiPermitAuthority, WifiPermitConfig},
            uplink::WifiHostAssessment,
        };
        use lp_agent_proto::WifiDirectHostStatus;

        let auth = Arc::new(WifiPermitAuthority::new_for_tests(WifiPermitConfig {
            check_interval: Duration::from_secs(60),
            evidence_ttl: Duration::from_secs(600),
            inspect_timeout: Duration::from_secs(5),
        }));
        let assessment = WifiHostAssessment {
            primary_uplink: PrimaryUplinkKind::Wired,
            host_status: WifiDirectHostStatus::Ready,
            interfaces: Vec::new(),
            eligible_nic_ids: vec![nic_id.to_owned()],
            scan_restricted_by_location: false,
        };
        let _ = auth.update_from_assessment_for_tests(assessment, Instant::now());
        let mut lease = auth
            .issue_nic_handle_for_tests(nic_id)
            .expect("unit test permit must be valid");
        lease._test_keepalive = Some(auth);
        lease
    }
}

/// Revocable cleanup permit required by [`crate::wifi::WifiDirectBackend::disconnect`].
///
/// Can ONLY be minted when BOTH:
/// 1. Fresh, unexpired primary-uplink protection evidence proves `nic_id` is NOT protected, AND
/// 2. The pool supplies an [`AgentSecondaryLinkRecord`] proving this agent created the secondary
///    link on `nic_id`.
#[derive(Clone)]
pub struct WifiCleanupPermit {
    pub(super) rx: watch::Receiver<WifiPermitSnapshot>,
    pub(super) generation: u64,
    pub(super) peer_epoch: u64,
    pub(super) live_peer_epoch: Arc<AtomicU64>,
    pub(super) record: AgentSecondaryLinkRecord,
    pub(super) cancel_tokens: Vec<CancelToken>,
}

impl sealed::Sealed for WifiCleanupPermit {}

impl WifiWritePermit for WifiCleanupPermit {
    fn check(&self) -> WifiResult<()> {
        WifiCleanupPermit::check(self)
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn peer_epoch(&self) -> u64 {
        self.peer_epoch
    }

    fn is_cancelled(&self) -> bool {
        self.cancel_tokens.iter().any(CancelToken::is_cancelled)
    }

    fn nic_id(&self) -> Option<&str> {
        Some(self.record.nic_id())
    }
}

impl WifiCleanupPermit {
    pub fn record(&self) -> &AgentSecondaryLinkRecord {
        &self.record
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn peer_epoch(&self) -> u64 {
        self.peer_epoch
    }

    /// Derives a child cleanup permit linked to a [`CancelOnDrop`] guard.
    pub fn with_cancel_on_drop(&self) -> (Self, CancelOnDrop) {
        let token = CancelToken::new();
        let mut child = self.clone();
        child.cancel_tokens.push(token.clone());
        (child, CancelOnDrop::new(token))
    }

    /// Synchronously verifies that cleanup authorization is still uncancelled, same-peer-epoch,
    /// same-generation, backed by fresh protection evidence, and that the bound NIC is still
    /// unprotected.
    pub fn check(&self) -> WifiResult<()> {
        check_cancel_tokens(&self.cancel_tokens)?;
        let current_epoch = self.live_peer_epoch.load(Ordering::Acquire);
        if current_epoch != self.peer_epoch {
            return Err(WifiError::UplinkUnknown);
        }
        let now = Instant::now();
        let snap = self.rx.borrow();
        if !snap.matches_peer_epoch(self.peer_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if snap.generation != self.generation {
            return Err(WifiError::Disconnected(
                "无线直连清理许可代际已更新，已中止断开操作".into(),
            ));
        }
        if !snap.can_safely_cleanup_nic_at(self.record.nic_id(), now) {
            if snap.is_nic_protected(self.record.nic_id()) {
                return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
            }
            return Err(WifiError::PermissionDenied(
                "缺少有效的主上行保护证据，已拒绝断开无线网卡".into(),
            ));
        }
        Ok(())
    }
}

/// Revocable leftover-recovery permit required by
/// [`crate::wifi::WifiDirectBackend::recover_leftover_state`].
///
/// Can ONLY be minted when fresh, unexpired protection evidence under the current peer epoch
/// proves `PrimaryUplinkKind::Wired`.
#[derive(Clone)]
pub struct WifiRecoveryPermit {
    pub(super) rx: watch::Receiver<WifiPermitSnapshot>,
    pub(super) generation: u64,
    pub(super) peer_epoch: u64,
    pub(super) live_peer_epoch: Arc<AtomicU64>,
    pub(super) excluded_in_use_nics: BTreeSet<String>,
    pub(super) cancel_tokens: Vec<CancelToken>,
}

impl sealed::Sealed for WifiRecoveryPermit {}

impl WifiWritePermit for WifiRecoveryPermit {
    fn check(&self) -> WifiResult<()> {
        WifiRecoveryPermit::check(self)
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn peer_epoch(&self) -> u64 {
        self.peer_epoch
    }

    fn is_cancelled(&self) -> bool {
        self.cancel_tokens.iter().any(CancelToken::is_cancelled)
    }

    fn nic_id(&self) -> Option<&str> {
        None
    }
}

impl WifiRecoveryPermit {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn peer_epoch(&self) -> u64 {
        self.peer_epoch
    }

    /// Returns the set of secondary NIC IDs currently in use by this process run that leftover
    /// crash recovery MUST NOT disconnect or remove restore records for.
    pub fn excluded_in_use_nics(&self) -> &BTreeSet<String> {
        &self.excluded_in_use_nics
    }

    /// Returns `true` when `nic_id` is actively in use by this run and must be skipped by
    /// leftover crash recovery.
    pub fn is_nic_in_use(&self, nic_id: &str) -> bool {
        let key = nic_id.trim();
        !key.is_empty()
            && self
                .excluded_in_use_nics
                .iter()
                .any(|in_use| in_use.eq_ignore_ascii_case(key))
    }

    /// Derives a child recovery permit linked to a [`CancelOnDrop`] guard.
    pub fn with_cancel_on_drop(&self) -> (Self, CancelOnDrop) {
        let token = CancelToken::new();
        let mut child = self.clone();
        child.cancel_tokens.push(token.clone());
        (child, CancelOnDrop::new(token))
    }

    /// Synchronously verifies that recovery authorization is still uncancelled, same-peer-epoch,
    /// same-generation, fresh, and backed by proven wired uplink protection evidence.
    pub fn check(&self) -> WifiResult<()> {
        check_cancel_tokens(&self.cancel_tokens)?;
        let current_epoch = self.live_peer_epoch.load(Ordering::Acquire);
        if current_epoch != self.peer_epoch {
            return Err(WifiError::UplinkUnknown);
        }
        let now = Instant::now();
        let snap = self.rx.borrow();
        if !snap.matches_peer_epoch(self.peer_epoch) {
            return Err(WifiError::UplinkUnknown);
        }
        if snap.generation != self.generation {
            return Err(WifiError::Disconnected(
                "无线直连恢复许可代际已更新，已中止残留恢复".into(),
            ));
        }
        if !snap.can_safely_recover_leftover_at(now) {
            return Err(snap.blocking_error_at(now));
        }
        Ok(())
    }
}
