//! Platform-side per-agent concurrency quota manager: tracks total, per-transport, and
//! per-adapter occupancy across print jobs, manual maintenance operations, background polls,
//! auto-probes, reconnected `active_jobs`, and timeout-detached in-flight jobs.

use lp_agent_proto::{ActiveJobSnapshot, AgentCapabilities, ReportedDevice, TransportKind};
use serde::Serialize;
use std::{
    collections::HashMap,
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{sync::Notify, time::Instant};

/// Default brief wait for operator-initiated manual operations (sync / tape feed / settings / cancel).
pub const DEFAULT_MANUAL_OP_WAIT: Duration = Duration::from_millis(1_500);
/// Default wait for concurrent auto-probes on an idle constrained agent so multiple newly attached
/// Bluetooth printers probe sequentially without tripping over each other.
pub const DEFAULT_AUTO_PROBE_WAIT: Duration = Duration::from_secs(8);

/// Marker error indicating that an agent's concurrency capacity is currently full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentBusyError;

impl fmt::Display for AgentBusyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("代理繁忙")
    }
}

impl std::error::Error for AgentBusyError {}

/// Returns `true` when `err` (or any source in its chain) is [`AgentBusyError`].
pub fn is_agent_busy_error(err: &anyhow::Error) -> bool {
    err.chain()
        .any(|cause| cause.downcast_ref::<AgentBusyError>().is_some())
}

/// Kind of platform operation currently occupying one agent concurrency slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseKind {
    PrintJob,
    ManualOp,
    BackgroundPoll,
    AutoProbe,
}

/// Per-adapter occupancy view serialized under `/api/agents`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdapterCapacityView {
    pub adapter_id: String,
    pub used: u32,
    pub limit: Option<u32>,
}

/// Per-transport occupancy view serialized under `/api/agents`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TransportCapacityView {
    pub transport: TransportKind,
    pub used: u32,
    pub limit: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub adapters: Vec<AdapterCapacityView>,
}

/// Full runtime occupancy summary serialized under `/api/agents` for online agents that declare
/// capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentCapacityView {
    pub total_used: u32,
    pub total_limit: Option<u32>,
    pub transports: Vec<TransportCapacityView>,
}

#[derive(Debug, Clone)]
struct LeaseEntry {
    lease_id: u64,
    kind: LeaseKind,
    printer_id: Option<String>,
    device_key: String,
    transport: TransportKind,
    adapter_id: Option<String>,
}

#[derive(Debug, Clone)]
struct InflightEntry {
    printer_id: Option<String>,
    device_key: String,
    transport: Option<TransportKind>,
    adapter_id: Option<String>,
}

#[derive(Debug)]
struct AgentSlotState {
    conn_id: u64,
    capabilities: Option<AgentCapabilities>,
    leases: Vec<LeaseEntry>,
    reconnected_jobs: HashMap<String, InflightEntry>,
    detached_inflight_jobs: HashMap<String, InflightEntry>,
}

impl AgentSlotState {
    fn total_used(&self) -> u32 {
        (self.leases.len() + self.reconnected_jobs.len() + self.detached_inflight_jobs.len()) as u32
    }

    fn transport_used(&self, transport: TransportKind) -> u32 {
        let from_leases = self
            .leases
            .iter()
            .filter(|l| l.transport == transport)
            .count();
        let from_reconnected = self
            .reconnected_jobs
            .values()
            .filter(|j| j.transport == Some(transport))
            .count();
        let from_detached = self
            .detached_inflight_jobs
            .values()
            .filter(|j| j.transport == Some(transport))
            .count();
        (from_leases + from_reconnected + from_detached) as u32
    }

    fn resolved_adapter<'a>(
        caps: &'a AgentCapabilities,
        transport: TransportKind,
        adapter_id: Option<&'a str>,
    ) -> Option<&'a str> {
        if let Some(id) = adapter_id {
            return Some(id);
        }
        let tcap = caps.transport(transport)?;
        if tcap.adapters.len() == 1 {
            Some(tcap.adapters[0].adapter_id.as_str())
        } else {
            None
        }
    }

    fn adapter_used(&self, caps: &AgentCapabilities, transport: TransportKind, aid: &str) -> u32 {
        let matches_entry = |t: Option<TransportKind>, a: Option<&str>| -> bool {
            t == Some(transport) && Self::resolved_adapter(caps, transport, a) == Some(aid)
        };
        let from_leases = self
            .leases
            .iter()
            .filter(|l| matches_entry(Some(l.transport), l.adapter_id.as_deref()))
            .count();
        let from_reconnected = self
            .reconnected_jobs
            .values()
            .filter(|j| matches_entry(j.transport, j.adapter_id.as_deref()))
            .count();
        let from_detached = self
            .detached_inflight_jobs
            .values()
            .filter(|j| matches_entry(j.transport, j.adapter_id.as_deref()))
            .count();
        (from_leases + from_reconnected + from_detached) as u32
    }

    fn can_acquire(&self, transport: TransportKind, adapter_id: Option<&str>) -> bool {
        let Some(caps) = &self.capabilities else {
            return true;
        };
        if let Some(limit) = caps.total_max_concurrent
            && self.total_used() >= limit
        {
            return false;
        }
        let Some(tcap) = caps.transport(transport) else {
            return true;
        };
        if let Some(tlimit) = tcap.max_concurrent
            && self.transport_used(transport) >= tlimit
        {
            return false;
        }
        if let Some(aid) = Self::resolved_adapter(caps, transport, adapter_id)
            && let Some(alimit) = tcap.adapter(aid).and_then(|a| a.max_concurrent)
            && self.adapter_used(caps, transport, aid) >= alimit
        {
            return false;
        }
        true
    }

    fn has_active_print_in_scope(
        &self,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> bool {
        let Some(caps) = &self.capabilities else {
            return false;
        };
        let target_aid = Self::resolved_adapter(caps, transport, adapter_id);
        let shares_limit = |t: Option<TransportKind>, a: Option<&str>| -> bool {
            if caps.total_max_concurrent.is_some()
                && self.total_used() + 1 >= caps.total_max_concurrent.unwrap_or(u32::MAX)
            {
                return true;
            }
            if t != Some(transport) {
                return false;
            }
            let Some(tcap) = caps.transport(transport) else {
                return false;
            };
            if tcap.max_concurrent.is_some() {
                return true;
            }
            if let Some(aid) = target_aid
                && Self::resolved_adapter(caps, transport, a) == Some(aid)
                && tcap.adapter(aid).and_then(|ad| ad.max_concurrent).is_some()
            {
                return true;
            }
            false
        };
        self.leases.iter().any(|l| {
            l.kind == LeaseKind::PrintJob
                && shares_limit(Some(l.transport), l.adapter_id.as_deref())
        }) || self
            .reconnected_jobs
            .values()
            .any(|j| shares_limit(j.transport, j.adapter_id.as_deref()))
            || self
                .detached_inflight_jobs
                .values()
                .any(|j| shares_limit(j.transport, j.adapter_id.as_deref()))
    }

    fn has_active_usage_for_channel(
        &self,
        printer_id: &str,
        transport: TransportKind,
        device_key: &str,
    ) -> bool {
        let matches_target = |pid: Option<&str>, t: Option<TransportKind>, key: &str| -> bool {
            pid == Some(printer_id)
                || (key.eq_ignore_ascii_case(device_key) && (t.is_none() || t == Some(transport)))
        };
        self.leases
            .iter()
            .any(|l| matches_target(l.printer_id.as_deref(), Some(l.transport), &l.device_key))
            || self
                .reconnected_jobs
                .values()
                .any(|j| matches_target(j.printer_id.as_deref(), j.transport, &j.device_key))
            || self
                .detached_inflight_jobs
                .values()
                .any(|j| matches_target(j.printer_id.as_deref(), j.transport, &j.device_key))
    }

    fn would_compete_with_waiting_job(
        &self,
        poll_transport: TransportKind,
        poll_adapter: Option<&str>,
        job_transport: TransportKind,
        job_adapter: Option<&str>,
    ) -> bool {
        let Some(caps) = &self.capabilities else {
            return false;
        };
        if let Some(total_limit) = caps.total_max_concurrent
            && self.total_used().saturating_add(1) >= total_limit
        {
            return true;
        }
        if poll_transport != job_transport {
            return false;
        }
        let Some(tcap) = caps.transport(poll_transport) else {
            return false;
        };
        if let Some(tlimit) = tcap.max_concurrent
            && self.transport_used(poll_transport).saturating_add(1) >= tlimit
        {
            return true;
        }
        let poll_aid = Self::resolved_adapter(caps, poll_transport, poll_adapter);
        let job_aid = Self::resolved_adapter(caps, job_transport, job_adapter);
        if let (Some(pa), Some(ja)) = (poll_aid, job_aid)
            && pa == ja
            && let Some(alimit) = tcap.adapter(pa).and_then(|a| a.max_concurrent)
            && self
                .adapter_used(caps, poll_transport, pa)
                .saturating_add(1)
                >= alimit
        {
            return true;
        }
        false
    }

    fn capacity_view(&self) -> Option<AgentCapacityView> {
        let caps = self.capabilities.as_ref()?;
        let transports = caps
            .transports
            .iter()
            .map(|t| {
                let adapters = t
                    .adapters
                    .iter()
                    .map(|a| AdapterCapacityView {
                        adapter_id: a.adapter_id.clone(),
                        used: self.adapter_used(caps, t.transport, &a.adapter_id),
                        limit: a.max_concurrent,
                    })
                    .collect();
                TransportCapacityView {
                    transport: t.transport,
                    used: self.transport_used(t.transport),
                    limit: t.max_concurrent,
                    adapters,
                }
            })
            .collect();
        Some(AgentCapacityView {
            total_used: self.total_used(),
            total_limit: caps.total_max_concurrent,
            transports,
        })
    }
}

/// RAII concurrency slot guard. Dropping releases the slot and wakes waiting schedulers.
pub struct AgentSlotGuard {
    concurrency: Arc<AgentConcurrency>,
    agent_id: String,
    conn_id: u64,
    lease_id: u64,
    active: bool,
}

impl AgentSlotGuard {
    /// Converts this live lease into a detached in-flight reservation when the platform's wait
    /// budget expires while the agent WebSocket is still connected. Released once the agent sends
    /// the terminal `job.result` or disconnects.
    pub fn detach_as_inflight(
        mut self,
        job_id: String,
        printer_id: Option<String>,
        device_key: String,
        transport: TransportKind,
        adapter_id: Option<String>,
    ) {
        self.active = false;
        let mut states = self.concurrency.states.lock().expect("concurrency lock");
        if let Some(st) = states.get_mut(&self.agent_id)
            && st.conn_id == self.conn_id
        {
            st.leases.retain(|l| l.lease_id != self.lease_id);
            st.detached_inflight_jobs.insert(
                job_id,
                InflightEntry {
                    printer_id,
                    device_key,
                    transport: Some(transport),
                    adapter_id,
                },
            );
        }
    }
}

impl Drop for AgentSlotGuard {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let released = {
            let mut states = self.concurrency.states.lock().expect("concurrency lock");
            if let Some(st) = states.get_mut(&self.agent_id)
                && st.conn_id == self.conn_id
            {
                let before = st.leases.len();
                st.leases.retain(|l| l.lease_id != self.lease_id);
                st.leases.len() < before
            } else {
                false
            }
        };
        if released {
            self.concurrency.notify.notify_waiters();
        }
    }
}

/// Process-local concurrency coordinator owned by [`super::hub::AgentHub`].
#[derive(Default)]
pub struct AgentConcurrency {
    next_lease_id: AtomicU64,
    states: Mutex<HashMap<String, AgentSlotState>>,
    notify: Notify,
}

impl AgentConcurrency {
    pub fn slot_released_notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.notify.notified()
    }

    /// Initializes concurrency state for a newly authenticated agent session, reconstructing any
    /// in-flight slots reported in `agent.hello.active_jobs`.
    pub fn register_session(
        &self,
        agent_id: &str,
        conn_id: u64,
        capabilities: Option<AgentCapabilities>,
        active_jobs: &[ActiveJobSnapshot],
        inferred_by_device_key: &HashMap<String, (Option<String>, Option<TransportKind>)>,
    ) {
        let mut reconnected = HashMap::new();
        for snap in active_jobs {
            let inferred = inferred_by_device_key
                .get(&snap.device_key)
                .or_else(|| inferred_by_device_key.get(&snap.device_key.to_ascii_uppercase()));
            let printer_id = inferred.and_then(|(pid, _)| pid.clone());
            let transport = snap.transport.or_else(|| inferred.and_then(|(_, tr)| *tr));
            reconnected.insert(
                snap.job_id.clone(),
                InflightEntry {
                    printer_id,
                    device_key: snap.device_key.clone(),
                    transport,
                    adapter_id: snap.adapter_id.clone(),
                },
            );
        }
        {
            let mut states = self.states.lock().expect("concurrency lock");
            states.insert(
                agent_id.to_owned(),
                AgentSlotState {
                    conn_id,
                    capabilities: capabilities.map(AgentCapabilities::normalized),
                    leases: Vec::new(),
                    reconnected_jobs: reconnected,
                    detached_inflight_jobs: HashMap::new(),
                },
            );
        }
        self.notify.notify_waiters();
    }

    /// Applies a dynamic `agent.capabilities` update and wakes waiters (for example when a second
    /// Bluetooth adapter is plugged in).
    pub fn update_capabilities(
        &self,
        agent_id: &str,
        conn_id: u64,
        capabilities: AgentCapabilities,
    ) {
        let updated = {
            let mut states = self.states.lock().expect("concurrency lock");
            if let Some(st) = states.get_mut(agent_id)
                && st.conn_id == conn_id
            {
                st.capabilities = Some(capabilities.normalized());
                true
            } else {
                false
            }
        };
        if updated {
            self.notify.notify_waiters();
        }
    }

    /// Backfills missing `transport` / `adapter_id` on reconstructed in-flight jobs once the
    /// agent's inventory snapshot arrives.
    pub fn backfill_from_inventory(
        &self,
        agent_id: &str,
        conn_id: u64,
        devices: &[ReportedDevice],
    ) {
        let mut states = self.states.lock().expect("concurrency lock");
        let Some(st) = states.get_mut(agent_id) else {
            return;
        };
        if st.conn_id != conn_id {
            return;
        }
        for entry in st
            .reconnected_jobs
            .values_mut()
            .chain(st.detached_inflight_jobs.values_mut())
        {
            if let Some(dev) = devices.iter().find(|d| {
                d.device_key.eq_ignore_ascii_case(&entry.device_key)
                    && entry.transport.is_none_or(|t| t == d.transport)
            }) {
                if entry.transport.is_none() {
                    entry.transport = Some(dev.transport);
                }
                if entry.adapter_id.is_none() {
                    entry.adapter_id = dev.adapter_id.clone();
                }
            }
        }
    }

    /// Clears all concurrency slots owned by `conn_id` on disconnect or forced removal.
    pub fn clear_session(&self, agent_id: &str, conn_id: u64) {
        let removed = {
            let mut states = self.states.lock().expect("concurrency lock");
            if states.get(agent_id).is_some_and(|s| s.conn_id == conn_id) {
                states.remove(agent_id);
                true
            } else {
                false
            }
        };
        if removed {
            self.notify.notify_waiters();
        }
    }

    /// Releases a reconstructed or timeout-detached in-flight job reservation when its terminal
    /// `job.result` arrives. Returns `true` when an entry was cleared.
    pub fn on_job_result(&self, agent_id: &str, job_id: &str) -> bool {
        let cleared = {
            let mut states = self.states.lock().expect("concurrency lock");
            if let Some(st) = states.get_mut(agent_id) {
                let a = st.reconnected_jobs.remove(job_id).is_some();
                let b = st.detached_inflight_jobs.remove(job_id).is_some();
                a || b
            } else {
                false
            }
        };
        if cleared {
            self.notify.notify_waiters();
        }
        cleared
    }

    pub fn capabilities(&self, agent_id: &str) -> Option<AgentCapabilities> {
        self.states
            .lock()
            .expect("concurrency lock")
            .get(agent_id)
            .and_then(|st| st.capabilities.clone())
    }

    pub fn capacity_view(&self, agent_id: &str) -> Option<AgentCapacityView> {
        self.states
            .lock()
            .expect("concurrency lock")
            .get(agent_id)
            .and_then(AgentSlotState::capacity_view)
    }

    /// Returns `true` when the printer's active channel is blocked by another active operation on
    /// the same constrained agent scope (used to project real-time `"agent_busy"` status).
    pub fn is_channel_agent_busy(
        &self,
        agent_id: &str,
        printer_id: &str,
        transport: TransportKind,
        device_key: &str,
        adapter_id: Option<&str>,
    ) -> bool {
        let states = self.states.lock().expect("concurrency lock");
        let Some(st) = states.get(agent_id) else {
            return false;
        };
        if st.capabilities.is_none() {
            return false;
        }
        if st.has_active_usage_for_channel(printer_id, transport, device_key) {
            return false;
        }
        !st.can_acquire(transport, adapter_id)
    }

    /// Returns `true` when acquiring a background poll on `(transport, adapter_id)` would compete
    /// with any claimable queued print job in `waiting_jobs` (`(transport, adapter_id)`).
    /// Returns `true` when any claimable queued print job would compete for the same constrained
    /// concurrency scope (independent of whether another non-print probe currently holds a slot).
    pub fn waiting_jobs_compete(
        &self,
        agent_id: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
        waiting_jobs: &[(TransportKind, Option<String>)],
    ) -> bool {
        if waiting_jobs.is_empty() {
            return false;
        }
        let states = self.states.lock().expect("concurrency lock");
        let Some(st) = states.get(agent_id) else {
            return false;
        };
        if st.capabilities.is_none() {
            return false;
        }
        waiting_jobs.iter().any(|(jt, ja)| {
            st.would_compete_with_waiting_job(transport, adapter_id, *jt, ja.as_deref())
        })
    }

    pub fn background_poll_must_yield(
        &self,
        agent_id: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
        waiting_jobs: &[(TransportKind, Option<String>)],
    ) -> bool {
        let states = self.states.lock().expect("concurrency lock");
        let Some(st) = states.get(agent_id) else {
            return false;
        };
        if st.capabilities.is_none() {
            return false;
        }
        if !st.can_acquire(transport, adapter_id) {
            return true;
        }
        waiting_jobs.iter().any(|(jt, ja)| {
            st.would_compete_with_waiting_job(transport, adapter_id, *jt, ja.as_deref())
        })
    }

    /// Attempts to reserve one slot immediately without blocking.
    /// Returns `Ok(None)` when the agent is offline or legacy (unlimited).
    pub fn try_acquire(
        self: &Arc<Self>,
        agent_id: &str,
        kind: LeaseKind,
        printer_id: Option<&str>,
        device_key: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> Result<Option<AgentSlotGuard>, AgentBusyError> {
        let mut states = self.states.lock().expect("concurrency lock");
        let Some(st) = states.get_mut(agent_id) else {
            return Ok(None);
        };
        if st.capabilities.is_none() {
            return Ok(None);
        }
        if !st.can_acquire(transport, adapter_id) {
            return Err(AgentBusyError);
        }
        let lease_id = self.next_lease_id.fetch_add(1, Ordering::Relaxed) + 1;
        let conn_id = st.conn_id;
        st.leases.push(LeaseEntry {
            lease_id,
            kind,
            printer_id: printer_id.map(str::to_owned),
            device_key: device_key.to_owned(),
            transport,
            adapter_id: adapter_id.map(str::to_owned),
        });
        Ok(Some(AgentSlotGuard {
            concurrency: self.clone(),
            agent_id: agent_id.to_owned(),
            conn_id,
            lease_id,
            active: true,
        }))
    }

    /// Waits briefly (up to `wait`) for a concurrency slot for a manual operator action.
    #[allow(clippy::too_many_arguments)]
    pub async fn acquire_with_wait(
        self: &Arc<Self>,
        agent_id: &str,
        kind: LeaseKind,
        printer_id: Option<&str>,
        device_key: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
        wait: Duration,
    ) -> Result<Option<AgentSlotGuard>, AgentBusyError> {
        let deadline = Instant::now() + wait;
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            match self.try_acquire(
                agent_id, kind, printer_id, device_key, transport, adapter_id,
            ) {
                Ok(guard) => return Ok(guard),
                Err(AgentBusyError) => {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        return Err(AgentBusyError);
                    };
                    if remaining.is_zero() {
                        return Err(AgentBusyError);
                    }
                    tokio::select! {
                        _ = &mut notified => {}
                        _ = tokio::time::sleep(remaining) => return Err(AgentBusyError),
                    }
                }
            }
        }
    }

    /// Acquires a slot for an automatic inventory/attach probe: yields immediately if a print job
    /// is active or waiting on the same constrained scope, but waits briefly for peer auto-probes
    /// on an idle host so newly connected Bluetooth printers finish probing sequentially.
    #[allow(clippy::too_many_arguments)]
    pub async fn acquire_auto_probe_with_wait<F>(
        self: &Arc<Self>,
        agent_id: &str,
        printer_id: Option<&str>,
        device_key: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
        wait: Duration,
        has_waiting_print_jobs: F,
    ) -> Result<Option<AgentSlotGuard>, AgentBusyError>
    where
        F: Fn() -> bool,
    {
        let deadline = Instant::now() + wait;
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if has_waiting_print_jobs() {
                return Err(AgentBusyError);
            }
            let print_active = {
                let states = self.states.lock().expect("concurrency lock");
                states
                    .get(agent_id)
                    .is_some_and(|st| st.has_active_print_in_scope(transport, adapter_id))
            };
            if print_active {
                return Err(AgentBusyError);
            }
            match self.try_acquire(
                agent_id,
                LeaseKind::AutoProbe,
                printer_id,
                device_key,
                transport,
                adapter_id,
            ) {
                Ok(guard) => return Ok(guard),
                Err(AgentBusyError) => {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        return Err(AgentBusyError);
                    };
                    if remaining.is_zero() {
                        return Err(AgentBusyError);
                    }
                    tokio::select! {
                        _ = &mut notified => {}
                        _ = tokio::time::sleep(remaining) => return Err(AgentBusyError),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "concurrency_tests.rs"]
mod tests;
