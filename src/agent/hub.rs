//! In-memory coordination hub for online local agents: live WebSocket sessions, request/response
//! correlation, in-flight job tracking, one-time payload tickets, enrollment rate limiting, and
//! automatic inventory reconciliation (Editor Lite switching + confirmed device auto-registration).

#[path = "hub_rpc.rs"]
mod rpc;
#[path = "hub_wifi.rs"]
mod wifi;

pub use self::rpc::PreRegCandidateToken;
pub use crate::agent::rate_limit::{
    ENROLL_GLOBAL_LIMIT, ENROLL_SOURCE_LIMIT, ENROLL_WINDOW, EnrollSource,
};
use crate::{
    AppState,
    agent::{
        InstallerAvailability,
        channels::ChannelKey,
        concurrency::{
            AgentBusyError, AgentCapacityView, AgentConcurrency, AgentSlotGuard,
            DEFAULT_MANUAL_OP_WAIT, LeaseKind,
        },
        default_dist_dir, installer_availability,
        rate_limit::EnrollRateLimiter,
        reconcile,
    },
    model::now,
};
use lp_agent_proto::{
    ActiveJobSnapshot, AgentCapabilities, AgentDeviceEvent, AgentInventory, AgentSelectionSnapshot,
    AgentSelectionState, DEFAULT_HEARTBEAT_SECS, DEFAULT_IDLE_TIMEOUT_SECS, Envelope, JobProgress,
    JobResult, MessageBody, ReportedDevice, SelectedDeviceRef, TransportKind, WifiDirectHostStatus,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

/// Frame sent from the platform to a live WebSocket writer task.
#[derive(Debug)]
pub enum OutboundFrame {
    Envelope(Box<Envelope>),
    Close,
}

/// Real-time events forwarded to an active agent print-job dispatcher.
#[derive(Debug)]
pub enum JobChannelEvent {
    Progress(JobProgress),
    Result(JobResult),
    Disconnected,
}

/// Configurable keepalive and concurrency-wait timings (overridable in fast tests).
#[derive(Debug, Clone, Copy)]
pub struct AgentTimingConfig {
    pub heartbeat_secs: u64,
    pub idle_timeout_secs: u64,
    pub heartbeat_override: Option<Duration>,
    pub idle_timeout_override: Option<Duration>,
    pub manual_op_wait_override: Option<Duration>,
}

impl Default for AgentTimingConfig {
    fn default() -> Self {
        Self {
            heartbeat_secs: DEFAULT_HEARTBEAT_SECS,
            idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
            heartbeat_override: None,
            idle_timeout_override: None,
            manual_op_wait_override: None,
        }
    }
}

/// Public snapshot of an online agent session for admin listing APIs.
#[derive(Debug, Clone)]
pub struct OnlineAgentSnapshot {
    pub connected_at: i64,
    pub last_seen_at: i64,
    pub devices: Vec<ReportedDevice>,
    pub editor_lite_errors: HashMap<String, String>,
    pub features: Vec<String>,
    pub wifi_direct_status: Option<WifiDirectHostStatus>,
    pub selection_configured: bool,
    pub selection_unknown: bool,
    pub selected_devices: Option<Vec<SelectedDeviceRef>>,
}

#[derive(Debug, Clone, Default)]
pub(crate) enum SessionSelectionState {
    Known {
        selected_canonical: HashSet<ChannelKey>,
        selected_refs: Vec<SelectedDeviceRef>,
    },
    Empty,
    #[default]
    Unknown,
}

impl SessionSelectionState {
    /// Converts a wire selection snapshot into `SessionSelectionState`, failing closed to
    /// `Unknown` on contradictory or malformed payloads (`Known` with an empty list, or `Known`
    /// containing any blank `device_key`).
    pub(crate) fn from_proto(proto: AgentSelectionState) -> Self {
        match proto {
            AgentSelectionState::Known { selected_devices } => {
                if selected_devices.is_empty()
                    || selected_devices
                        .iter()
                        .any(|r| r.device_key.trim().is_empty())
                {
                    return Self::Unknown;
                }
                let selected_canonical: HashSet<ChannelKey> = selected_devices
                    .iter()
                    .map(|r| ChannelKey::new(r.transport, r.device_key.clone()).canonical())
                    .collect();
                if selected_canonical.is_empty() {
                    Self::Unknown
                } else {
                    Self::Known {
                        selected_canonical,
                        selected_refs: selected_devices,
                    }
                }
            }
            AgentSelectionState::Empty => Self::Empty,
            AgentSelectionState::Unknown => Self::Unknown,
        }
    }

    pub(crate) fn is_configured(&self) -> bool {
        matches!(self, Self::Known { selected_canonical, .. } if !selected_canonical.is_empty())
    }
}

pub(crate) struct LiveSession {
    pub(crate) conn_id: u64,
    tx: mpsc::UnboundedSender<OutboundFrame>,
    pub(crate) connected_at: i64,
    pub(crate) last_seen_at: i64,
    pub(crate) devices: BTreeMap<ChannelKey, ReportedDevice>,
    /// Monotonic counter incremented on EVERY device insert/update/remove/clear in this session.
    pub(crate) next_identity_version: u64,
    /// Per-channel identity version recorded when the latest observation for that key arrived.
    pub(crate) device_versions: HashMap<ChannelKey, u64>,
    pub(crate) channel_to_printer: HashMap<ChannelKey, String>,
    pub(crate) printer_to_channels: HashMap<String, Vec<ChannelKey>>,
    /// All channels bound to each printer during this session (survives temporary offline inventory
    /// refreshes so multi-channel selection checks still see temporarily offline peer channels).
    pub(crate) known_printer_channels: HashMap<String, HashSet<ChannelKey>>,
    pub(crate) editor_lite_errors: HashMap<String, String>,
    pub(crate) editor_lite_attempted: HashSet<String>,
    pub(crate) fbpl_probe_attempted: HashSet<String>,
    pub(crate) negotiated_features: Vec<String>,
    pub(crate) wifi_direct_status: Option<WifiDirectHostStatus>,
    pub(crate) selection_configured: bool,
    pub(crate) selection_state: SessionSelectionState,
}

impl LiveSession {
    fn bump_version(&mut self) -> u64 {
        self.next_identity_version = self.next_identity_version.saturating_add(1);
        self.next_identity_version
    }

    /// Inserts or updates `dev` at `key` and assigns a fresh monotonic per-session identity version.
    pub(crate) fn put_device(&mut self, key: ChannelKey, dev: ReportedDevice) -> u64 {
        let ver = self.bump_version();
        self.device_versions.insert(key.clone(), ver);
        self.devices.insert(key, dev);
        ver
    }

    /// Removes `key` from `devices` and clears its version (bumping the session counter).
    pub(crate) fn remove_device(&mut self, key: &ChannelKey) -> Option<ReportedDevice> {
        let _ = self.bump_version();
        self.device_versions.remove(key);
        self.devices.remove(key)
    }

    /// Clears all reported devices in this session and advances the monotonic identity counter.
    pub(crate) fn clear_devices(&mut self) {
        let _ = self.bump_version();
        self.device_versions.clear();
        self.devices.clear();
    }

    /// Advances the identity version for `key` after an in-place metadata update.
    pub(crate) fn touch_device_version(&mut self, key: &ChannelKey) -> u64 {
        let ver = self.bump_version();
        self.device_versions.insert(key.clone(), ver);
        ver
    }

    /// Returns the current identity version for `key` in this session, if present.
    pub(crate) fn device_identity_version(&self, key: &ChannelKey) -> Option<u64> {
        self.device_versions.get(key).copied()
    }
}

struct PendingRequest {
    agent_id: String,
    conn_id: u64,
    reply_tx: oneshot::Sender<Result<MessageBody, String>>,
}

struct ActiveJobEntry {
    agent_id: String,
    conn_id: u64,
    printer_id: String,
    transport: TransportKind,
    device_key: String,
    tx: mpsc::UnboundedSender<JobChannelEvent>,
}

struct PayloadTicketEntry {
    agent_id: String,
    job_id: String,
    ticket_hash: String,
    payload: Arc<Vec<u8>>,
    expires_at: i64,
}

/// Process-local runtime hub coordinating all connected local agents.
pub struct AgentHub {
    next_conn_id: AtomicU64,
    dist_dir: RwLock<PathBuf>,
    timing: RwLock<AgentTimingConfig>,
    pub(crate) sessions: Mutex<HashMap<String, LiveSession>>,
    pub(crate) concurrency: Arc<AgentConcurrency>,
    pending_requests: Mutex<HashMap<String, PendingRequest>>,
    active_jobs: Mutex<HashMap<String, ActiveJobEntry>>,
    payload_tickets: Mutex<HashMap<String, PayloadTicketEntry>>,
    enroll_limiter: Mutex<EnrollRateLimiter>,
}

impl Default for AgentHub {
    fn default() -> Self {
        Self {
            next_conn_id: AtomicU64::new(1),
            dist_dir: RwLock::new(default_dist_dir()),
            timing: RwLock::new(AgentTimingConfig::default()),
            sessions: Mutex::new(HashMap::new()),
            concurrency: Arc::new(AgentConcurrency::default()),
            pending_requests: Mutex::new(HashMap::new()),
            active_jobs: Mutex::new(HashMap::new()),
            payload_tickets: Mutex::new(HashMap::new()),
            enroll_limiter: Mutex::new(EnrollRateLimiter::default()),
        }
    }
}

impl AgentHub {
    pub fn dist_dir(&self) -> PathBuf {
        self.dist_dir.read().expect("dist_dir lock").clone()
    }

    pub fn set_dist_dir(&self, dir: PathBuf) {
        *self.dist_dir.write().expect("dist_dir lock") = dir;
    }

    pub fn installers(&self) -> InstallerAvailability {
        installer_availability(&self.dist_dir())
    }

    pub fn timing(&self) -> AgentTimingConfig {
        *self.timing.read().expect("timing lock")
    }

    pub fn manual_op_wait(&self) -> Duration {
        self.timing()
            .manual_op_wait_override
            .unwrap_or(DEFAULT_MANUAL_OP_WAIT)
    }

    pub fn slot_released_notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.concurrency.slot_released_notified()
    }

    pub fn register_concurrency_state(
        &self,
        agent_id: &str,
        conn_id: u64,
        capabilities: Option<AgentCapabilities>,
        active_jobs: &[ActiveJobSnapshot],
        inferred_by_device_key: &HashMap<String, (Option<String>, Option<TransportKind>)>,
    ) {
        self.concurrency.register_session(
            agent_id,
            conn_id,
            capabilities,
            active_jobs,
            inferred_by_device_key,
        );
    }

    pub fn update_capabilities(&self, agent_id: &str, conn_id: u64, caps: AgentCapabilities) {
        {
            let mut sessions = self.sessions.lock().expect("sessions lock");
            if let Some(session) = sessions.get_mut(agent_id)
                && session.conn_id == conn_id
                && caps.wifi_direct_status.is_some()
            {
                session.wifi_direct_status = caps.wifi_direct_status;
            }
        }
        self.concurrency
            .update_capabilities(agent_id, conn_id, caps);
    }

    pub fn backfill_concurrency_from_inventory(
        &self,
        agent_id: &str,
        conn_id: u64,
        devices: &[ReportedDevice],
    ) {
        self.concurrency
            .backfill_from_inventory(agent_id, conn_id, devices);
    }

    pub fn capabilities(&self, agent_id: &str) -> Option<AgentCapabilities> {
        self.concurrency.capabilities(agent_id)
    }

    pub fn capacity_view(&self, agent_id: &str) -> Option<AgentCapacityView> {
        self.concurrency.capacity_view(agent_id)
    }

    pub fn is_channel_agent_busy(
        &self,
        agent_id: &str,
        printer_id: &str,
        transport: TransportKind,
        device_key: &str,
        adapter_id: Option<&str>,
    ) -> bool {
        self.concurrency
            .is_channel_agent_busy(agent_id, printer_id, transport, device_key, adapter_id)
    }

    pub fn waiting_print_jobs_compete(
        &self,
        agent_id: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
        waiting_jobs: &[(TransportKind, Option<String>)],
    ) -> bool {
        self.concurrency
            .waiting_jobs_compete(agent_id, transport, adapter_id, waiting_jobs)
    }

    pub fn background_poll_must_yield(
        &self,
        agent_id: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
        waiting_jobs: &[(TransportKind, Option<String>)],
    ) -> bool {
        self.concurrency
            .background_poll_must_yield(agent_id, transport, adapter_id, waiting_jobs)
    }

    pub fn try_acquire_slot(
        &self,
        agent_id: &str,
        kind: LeaseKind,
        printer_id: Option<&str>,
        device_key: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> std::result::Result<Option<AgentSlotGuard>, AgentBusyError> {
        self.concurrency.try_acquire(
            agent_id, kind, printer_id, device_key, transport, adapter_id,
        )
    }

    pub async fn acquire_manual_op_slot(
        &self,
        agent_id: &str,
        printer_id: Option<&str>,
        device_key: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> std::result::Result<Option<AgentSlotGuard>, AgentBusyError> {
        self.concurrency
            .acquire_with_wait(
                agent_id,
                LeaseKind::ManualOp,
                printer_id,
                device_key,
                transport,
                adapter_id,
                self.manual_op_wait(),
            )
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn acquire_auto_probe_slot<F>(
        &self,
        agent_id: &str,
        printer_id: Option<&str>,
        device_key: &str,
        transport: TransportKind,
        adapter_id: Option<&str>,
        wait: Duration,
        has_waiting_print_jobs: F,
    ) -> std::result::Result<Option<AgentSlotGuard>, AgentBusyError>
    where
        F: Fn() -> bool,
    {
        self.concurrency
            .acquire_auto_probe_with_wait(
                agent_id,
                printer_id,
                device_key,
                transport,
                adapter_id,
                wait,
                has_waiting_print_jobs,
            )
            .await
    }

    #[doc(hidden)]
    pub fn set_timing(&self, timing: AgentTimingConfig) {
        *self.timing.write().expect("timing lock") = timing;
    }

    pub fn check_enroll_rate_limit(&self, source: &EnrollSource) -> Option<u64> {
        self.enroll_limiter
            .lock()
            .expect("enroll limiter lock")
            .check(source)
    }

    pub fn record_enroll_failure(&self, source: EnrollSource) {
        self.enroll_limiter
            .lock()
            .expect("enroll limiter lock")
            .record_failure(source);
    }

    #[doc(hidden)]
    pub fn advance_enroll_clock(&self, delta: Duration) {
        self.enroll_limiter
            .lock()
            .expect("enroll limiter lock")
            .time_offset += delta;
    }

    /// Registers a freshly authenticated WebSocket session, replacing any superseded connection.
    pub fn register_session(
        &self,
        agent_id: &str,
        tx: mpsc::UnboundedSender<OutboundFrame>,
    ) -> u64 {
        let conn_id = self.next_conn_id.fetch_add(1, Ordering::Relaxed);
        let ts = now();
        let replaced = {
            let mut sessions = self.sessions.lock().expect("sessions lock");
            sessions.insert(
                agent_id.to_owned(),
                LiveSession {
                    conn_id,
                    tx,
                    connected_at: ts,
                    last_seen_at: ts,
                    devices: BTreeMap::new(),
                    next_identity_version: 1,
                    device_versions: HashMap::new(),
                    channel_to_printer: HashMap::new(),
                    printer_to_channels: HashMap::new(),
                    known_printer_channels: HashMap::new(),
                    editor_lite_errors: HashMap::new(),
                    editor_lite_attempted: HashSet::new(),
                    fbpl_probe_attempted: HashSet::new(),
                    negotiated_features: Vec::new(),
                    wifi_direct_status: None,
                    selection_configured: false,
                    selection_state: SessionSelectionState::Unknown,
                },
            )
        };
        if let Some(old) = replaced {
            let _ = old.tx.send(OutboundFrame::Close);
            self.concurrency.clear_session(agent_id, old.conn_id);
            self.fail_waiters_for(agent_id, old.conn_id, "代理已重新连接");
        }
        conn_id
    }

    /// Removes a session if `conn_id` is still active; returns true when the agent went offline.
    pub fn unregister_session(&self, agent_id: &str, conn_id: u64) -> bool {
        let removed_active = {
            let mut sessions = self.sessions.lock().expect("sessions lock");
            if sessions.get(agent_id).is_some_and(|s| s.conn_id == conn_id) {
                sessions.remove(agent_id);
                true
            } else {
                false
            }
        };
        self.concurrency.clear_session(agent_id, conn_id);
        self.fail_waiters_for(agent_id, conn_id, "代理已断开");
        if removed_active {
            self.purge_tickets_for_agent(agent_id);
        }
        removed_active
    }

    /// Forces an active agent connection closed (e.g. after remote uninstall).
    pub fn kick_agent(&self, agent_id: &str) {
        let removed = {
            let mut sessions = self.sessions.lock().expect("sessions lock");
            sessions.remove(agent_id)
        };
        if let Some(session) = removed {
            let _ = session.tx.send(OutboundFrame::Close);
            self.concurrency.clear_session(agent_id, session.conn_id);
            self.fail_waiters_for(agent_id, session.conn_id, "代理已删除");
        }
        self.purge_tickets_for_agent(agent_id);
    }

    pub fn touch_session(&self, agent_id: &str, conn_id: u64) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get_mut(agent_id)
            && session.conn_id == conn_id
        {
            session.last_seen_at = now();
        }
    }

    pub fn is_online(&self, agent_id: &str) -> bool {
        self.sessions
            .lock()
            .expect("sessions lock")
            .contains_key(agent_id)
    }

    pub fn snapshot(&self, agent_id: &str) -> Option<OnlineAgentSnapshot> {
        let sessions = self.sessions.lock().expect("sessions lock");
        let s = sessions.get(agent_id)?;
        let (selection_unknown, selected_devices) = match &s.selection_state {
            SessionSelectionState::Known { selected_refs, .. } => {
                (false, Some(selected_refs.clone()))
            }
            SessionSelectionState::Empty => (false, Some(Vec::new())),
            SessionSelectionState::Unknown => (true, None),
        };
        Some(OnlineAgentSnapshot {
            connected_at: s.connected_at,
            last_seen_at: s.last_seen_at,
            devices: s.devices.values().cloned().collect(),
            editor_lite_errors: s.editor_lite_errors.clone(),
            features: s.negotiated_features.clone(),
            wifi_direct_status: s.wifi_direct_status,
            selection_configured: s.selection_configured,
            selection_unknown,
            selected_devices,
        })
    }

    pub fn reported_device(
        &self,
        agent_id: &str,
        transport: TransportKind,
        device_key: &str,
    ) -> Option<ReportedDevice> {
        let sessions = self.sessions.lock().expect("sessions lock");
        let key = ChannelKey::new(transport, device_key);
        sessions
            .get(agent_id)
            .and_then(|s| s.devices.get(&key).cloned())
    }

    pub fn printer_id_for_channel(
        &self,
        agent_id: &str,
        transport: TransportKind,
        device_key: &str,
    ) -> Option<String> {
        let sessions = self.sessions.lock().expect("sessions lock");
        let key = ChannelKey::new(transport, device_key);
        sessions
            .get(agent_id)
            .and_then(|s| s.channel_to_printer.get(&key).cloned())
    }

    /// Returns the channel pinned by an in-flight print job for `printer_id`, if any.
    /// Locks only `active_jobs` (safe to call while holding `sessions`).
    pub(crate) fn pinned_channel_for_printer_locked(&self, printer_id: &str) -> Option<ChannelKey> {
        let jobs = self.active_jobs.lock().expect("active_jobs lock");
        jobs.values()
            .find(|e| e.printer_id == printer_id)
            .map(|e| ChannelKey::new(e.transport, e.device_key.clone()))
    }

    pub fn pinned_channel_for_printer(&self, printer_id: &str) -> Option<ChannelKey> {
        self.pinned_channel_for_printer_locked(printer_id)
    }

    /// Returns all printer IDs that currently have an in-flight agent print job.
    /// Locks only `active_jobs` (safe to call while holding `sessions`).
    pub(crate) fn active_printer_ids_locked(&self) -> HashSet<String> {
        let jobs = self.active_jobs.lock().expect("active_jobs lock");
        jobs.values().map(|e| e.printer_id.clone()).collect()
    }

    pub fn set_editor_lite_error(&self, agent_id: &str, device_key: &str, err: Option<String>) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if let Some(s) = sessions.get_mut(agent_id) {
            if let Some(msg) = err {
                s.editor_lite_errors.insert(device_key.to_owned(), msg);
            } else {
                s.editor_lite_errors.remove(device_key);
            }
        }
    }

    pub fn clear_editor_lite_attempt(&self, agent_id: &str, device_key: &str) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if let Some(s) = sessions.get_mut(agent_id) {
            s.editor_lite_attempted.remove(device_key);
            s.editor_lite_errors.remove(device_key);
        }
    }

    /// Records a verified Editor Lite switch transition in the live session's device map so
    /// post-switch probing can verify the switched channel immediately even before an OS hotplug
    /// event arrives.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_editor_lite_switched(
        &self,
        agent_id: &str,
        conn_id: u64,
        old_key: &str,
        new_key: &str,
        manufacturer: &str,
        model: &str,
        adapter: &str,
    ) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        let Some(s) = sessions.get_mut(agent_id) else {
            return;
        };
        if s.conn_id != conn_id {
            return;
        }
        let old_ck = ChannelKey::new(TransportKind::Usb, old_key);
        let old_dev = if old_key != new_key {
            s.remove_device(&old_ck)
        } else {
            s.devices.get(&old_ck).cloned()
        };
        let target_ck = ChannelKey::new(TransportKind::Usb, new_key);
        let mut dev = s
            .devices
            .get(&target_ck)
            .cloned()
            .or(old_dev)
            .unwrap_or(ReportedDevice {
                device_key: new_key.to_owned(),
                transport: TransportKind::Usb,
                online: true,
                vid: None,
                pid: None,
                ieee1284_mfg: None,
                ieee1284_mdl: None,
                serial: None,
                port_path: None,
                location_warning: None,
                manufacturer: None,
                model: None,
                adapter: None,
                protocol_family: None,
                editor_lite: false,
                identification_confidence: lp_agent_proto::IdentificationConfidence::Confirmed,
                adapter_id: None,
                wifi_direct: None,
            });
        let (key_vid, key_pid) = crate::agent::channels::extract_usb_device_key_vid_pid(new_key)
            .map_or((None, None), |(v, p)| (Some(v), Some(p)));
        dev.device_key = new_key.to_owned();
        dev.online = true;
        dev.editor_lite = false;
        if let Some(v) = key_vid {
            dev.vid = Some(v);
        }
        if let Some(p) = key_pid {
            dev.pid = Some(p);
        }
        if dev.serial.is_none()
            && let Some(sn) = crate::agent::channels::extract_usb_device_key_serial(new_key)
        {
            dev.serial = Some(sn.to_owned());
        }
        dev.manufacturer = Some(manufacturer.to_owned());
        dev.model = Some(model.to_owned());
        dev.adapter = Some(adapter.to_owned());
        dev.identification_confidence = lp_agent_proto::IdentificationConfidence::Confirmed;
        s.put_device(target_ck, dev);
    }

    /// Processes a full `agent.inventory` snapshot for USB and Bluetooth Classic devices.
    pub fn apply_inventory(state: &AppState, agent_id: &str, conn_id: u64, inv: AgentInventory) {
        reconcile::reconcile_inventory(state, agent_id, conn_id, inv);
    }

    /// Processes an incremental `agent.device_event` hotplug / Bluetooth pairing transition.
    pub fn apply_device_event(
        state: &AppState,
        agent_id: &str,
        conn_id: u64,
        ev: AgentDeviceEvent,
    ) {
        reconcile::reconcile_device_event(state, agent_id, conn_id, ev);
    }

    /// Processes a single atomic, versioned `agent.selection_snapshot` and acknowledges valid
    /// explicit cancellation records after SQLite commit.
    pub fn apply_selection_snapshot(
        state: &AppState,
        agent_id: &str,
        conn_id: u64,
        snapshot: AgentSelectionSnapshot,
    ) {
        reconcile::reconcile_selection_snapshot(state, agent_id, conn_id, snapshot);
    }
}
