//! Per-device session orchestration across USB and Bluetooth Classic (SPP / RFCOMM):
//! exclusive locking, read-only status probing, job execution with pre-write durability,
//! Epson feed/settings, and Brother Editor Lite switching.

mod ble_ops;
mod brother;
mod brother_common;
mod brother_fbpl;
mod brother_ql;
mod brother_ql2;
mod brother_tdrj;
mod brother_vc500w;
mod bt_ops;
pub mod concurrency;
mod concurrency_hooks;
mod discovery_log;
mod epson;
mod epson_bt;
mod epson_common;
mod epson_ops;
mod helpers;
mod selection_hooks;
mod types;
mod usb_ops;
mod wifi_brother;
mod wifi_epson;
mod wifi_identity_commit;
mod wifi_ops;
mod wifi_vc500w;
mod wifi_verify;

pub use concurrency::{
    ConcurrencyOverrides, LimitSetting, build_capabilities, build_capabilities_with_wifi,
    parse_limit_str,
};
pub use types::SessionConfig;
pub use wifi_verify::{AutoVerifyOutcome, VerifiedWifiSetupDevice};

use crate::{
    agent_error, agent_info, agent_warn,
    ble::{BleBackend, unsupported::UnsupportedBleBackend},
    bt::{BtAdapterInfo, BtClassicBackend, unsupported::UnsupportedBtClassicBackend},
    catalog::CatalogStore,
    identify::{IdentifiedDevice, diagnose_usb_device},
    identify_ble::IdentifiedBleDevice,
    identify_bt::IdentifiedBtDevice,
    selection::SelectedDevicesStore,
    state::{WriteJournal, unix_now},
    usb::{UsbBackend, UsbResult},
    wifi::{
        UplinkHint, pool::WifiConnectionPool, secrets::WifiSecretStore,
        unsupported::UnsupportedWifiDirectBackend, uplink::WifiDirectConfig,
    },
};
use ble_ops::{BleScanState, CachedBleIdentity, new_ble_cache, new_ble_scan_state};
use bt_ops::{CachedBtIdentity, new_bt_cache};
use concurrency::ConcurrencyLimiter;
use discovery_log::DiscoveryLogTracker;
pub(crate) use discovery_log::{format_usb_recognized, format_usb_rejected};
pub(crate) use helpers::{
    cancel_err, emit_progress, encode_b64, job_pre_start_err, job_uncertain, map_usb_error,
    probe_err, settings_err, tape_feed_err, verify_sha256_hex,
};
use lp_agent_proto::{
    ActiveJobSnapshot, DeviceCancelRequest, DeviceCancelResult, DeviceProbeRequest,
    DeviceProbeResult, DeviceSettingsRequest, DeviceSettingsResult, DeviceTapeFeedRequest,
    DeviceTapeFeedResult, ErrorCode, JobDispatch, JobOutcome, JobProgress, JobResult,
    MAX_PAYLOAD_BYTES, RecentJobOutcome, SwitchEditorLiteRequest, SwitchEditorLiteResult,
    TransportKind,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};
use tokio::sync::{mpsc, watch};
pub(crate) use types::{DeviceSlot, PrintingFlagGuard, WriteActivityGuard};
use wifi_ops::WifiDiscoveryState;

type SlotKey = (TransportKind, String);
type SlotMap = Arc<Mutex<HashMap<SlotKey, Arc<DeviceSlot>>>>;

/// Coordinates all local USB, Bluetooth Classic, and BLE device access with per-device locking and
/// strict whitelist enforcement.
#[derive(Clone)]
pub struct DeviceManager {
    backend: Arc<dyn UsbBackend>,
    bt_backend: Arc<dyn BtClassicBackend>,
    ble_backend: Arc<dyn BleBackend>,
    catalog: CatalogStore,
    journal: Arc<WriteJournal>,
    config: SessionConfig,
    slots: SlotMap,
    bt_cache: Arc<Mutex<HashMap<String, CachedBtIdentity>>>,
    ble_cache: Arc<Mutex<HashMap<String, CachedBleIdentity>>>,
    ble_scan_state: Arc<Mutex<BleScanState>>,
    bt_device_adapters: Arc<Mutex<HashMap<String, Option<String>>>>,
    bt_adapters: Arc<Mutex<Vec<BtAdapterInfo>>>,
    limiter: ConcurrencyLimiter,
    active_jobs: Arc<Mutex<HashMap<String, ActiveJobSnapshot>>>,
    active_writes: Arc<watch::Sender<usize>>,
    discovery_log: Arc<Mutex<DiscoveryLogTracker>>,
    wifi_pool: WifiConnectionPool,
    wifi_state: Arc<Mutex<WifiDiscoveryState>>,
    wifi_supported: bool,
    wifi_feature_active: Arc<AtomicBool>,
    selection: Option<Arc<SelectedDevicesStore>>,
    runtime_status: Option<Arc<crate::runtime_status::RuntimeStatusTracker>>,
}

impl DeviceManager {
    pub fn new(
        backend: Arc<dyn UsbBackend>,
        catalog: CatalogStore,
        journal: Arc<WriteJournal>,
        config: SessionConfig,
    ) -> Self {
        let (active_writes, _rx) = watch::channel(0usize);
        let initial_caps = build_capabilities(
            &[TransportKind::Usb],
            &[],
            &config.concurrency_overrides,
            cfg!(windows),
        );
        let default_wifi_cfg = WifiDirectConfig::default();
        let wifi_miss_threshold = default_wifi_cfg.offline_miss_threshold;
        let wifi_pool = WifiConnectionPool::new(
            Arc::new(UnsupportedWifiDirectBackend),
            Arc::new(WifiSecretStore::in_memory()),
            default_wifi_cfg,
            UplinkHint::default(),
        );
        Self {
            backend,
            bt_backend: Arc::new(UnsupportedBtClassicBackend),
            ble_backend: Arc::new(UnsupportedBleBackend),
            catalog,
            journal,
            config,
            slots: Arc::new(Mutex::new(HashMap::new())),
            bt_cache: Arc::new(Mutex::new(new_bt_cache())),
            ble_cache: Arc::new(Mutex::new(new_ble_cache())),
            ble_scan_state: Arc::new(Mutex::new(new_ble_scan_state())),
            bt_device_adapters: Arc::new(Mutex::new(HashMap::new())),
            bt_adapters: Arc::new(Mutex::new(Vec::new())),
            limiter: ConcurrencyLimiter::new(initial_caps),
            active_jobs: Arc::new(Mutex::new(HashMap::new())),
            active_writes: Arc::new(active_writes),
            discovery_log: Arc::new(Mutex::new(DiscoveryLogTracker::default())),
            wifi_pool,
            wifi_state: Arc::new(Mutex::new(WifiDiscoveryState::new(wifi_miss_threshold))),
            wifi_supported: false,
            wifi_feature_active: Arc::new(AtomicBool::new(true)),
            selection: None,
            runtime_status: None,
        }
    }

    /// Attaches a Bluetooth Classic (SPP / RFCOMM) transport backend to this device manager.
    pub fn with_bluetooth(mut self, bt_backend: Arc<dyn BtClassicBackend>) -> Self {
        self.bt_backend = bt_backend;
        let seed_adapters = if self.bt_backend.is_supported() {
            vec![BtAdapterInfo {
                adapter_id: "default".to_owned(),
                address: None,
                powered: true,
            }]
        } else {
            Vec::new()
        };
        let caps = build_capabilities(
            &self.supported_transports(),
            &seed_adapters,
            &self.config.concurrency_overrides,
            cfg!(windows),
        );
        *self.bt_adapters.lock().expect("bt adapters lock poisoned") = seed_adapters;
        self.limiter.update_capabilities(caps);
        self
    }

    /// Attaches a Bluetooth Low Energy (BLE GATT) transport backend to this device manager.
    pub fn with_ble(mut self, ble_backend: Arc<dyn BleBackend>) -> Self {
        self.ble_backend = ble_backend;
        let adapters = self
            .bt_adapters
            .lock()
            .expect("bt adapters lock poisoned")
            .clone();
        let caps = build_capabilities(
            &self.supported_transports(),
            &adapters,
            &self.config.concurrency_overrides,
            cfg!(windows),
        );
        self.limiter.update_capabilities(caps);
        self
    }

    /// Returns true when Bluetooth Classic transport is enabled and supported on this manager.
    pub fn has_bluetooth(&self) -> bool {
        self.bt_backend.is_supported()
    }

    /// Returns true when BLE GATT transport is enabled and supported on this manager.
    pub fn has_ble(&self) -> bool {
        self.ble_backend.is_supported()
    }

    /// Reports the maximum concurrent BLE GATT connections supported by the attached BLE backend.
    pub fn ble_max_concurrent_connections(&self) -> usize {
        self.ble_backend.max_concurrent_connections()
    }

    /// Returns the transport kinds active on this device manager.
    pub fn supported_transports(&self) -> Vec<TransportKind> {
        let mut out = vec![TransportKind::Usb];
        if self.bt_backend.is_supported() {
            out.push(TransportKind::BtClassic);
        }
        if self.ble_backend.is_supported() {
            out.push(TransportKind::Ble);
        }
        out
    }

    /// Clears cached Brother Bluetooth Classic `ESC i S` model confirmations (e.g. after catalog update).
    pub fn clear_bt_identity_cache(&self) {
        self.bt_cache
            .lock()
            .expect("bt identity cache lock poisoned")
            .clear();
    }

    /// Clears cached BLE model confirmations and reachability entries (e.g. after catalog update).
    pub fn clear_ble_identity_cache(&self) {
        self.ble_cache
            .lock()
            .expect("ble identity cache lock poisoned")
            .clear();
    }

    /// Returns the number of currently active hardware-writing operations.
    pub fn active_write_count(&self) -> usize {
        *self.active_writes.borrow()
    }

    /// Waits until all in-flight hardware-writing operations finish or `timeout` elapses.
    /// Returns `true` if all active writes drained cleanly before the timeout.
    pub async fn wait_for_active_writes(&self, timeout: Duration) -> bool {
        let mut rx = self.active_writes.subscribe();
        if *rx.borrow_and_update() == 0 {
            return true;
        }
        tokio::time::timeout(timeout, rx.wait_for(|&count| count == 0))
            .await
            .is_ok_and(|res| res.is_ok())
    }

    pub fn backend(&self) -> &Arc<dyn UsbBackend> {
        &self.backend
    }

    pub fn bt_backend(&self) -> &Arc<dyn BtClassicBackend> {
        &self.bt_backend
    }

    pub fn ble_backend(&self) -> &Arc<dyn BleBackend> {
        &self.ble_backend
    }

    pub fn catalog(&self) -> &CatalogStore {
        &self.catalog
    }

    pub fn journal(&self) -> &Arc<WriteJournal> {
        &self.journal
    }

    pub fn config(&self) -> &SessionConfig {
        &self.config
    }

    pub(crate) fn bt_cache(&self) -> &Arc<Mutex<HashMap<String, CachedBtIdentity>>> {
        &self.bt_cache
    }

    pub(crate) fn ble_cache(&self) -> &Arc<Mutex<HashMap<String, CachedBleIdentity>>> {
        &self.ble_cache
    }

    pub(crate) fn ble_scan_state(&self) -> &Arc<Mutex<BleScanState>> {
        &self.ble_scan_state
    }

    pub(crate) fn any_ble_slot_busy_printing(&self) -> bool {
        use std::sync::atomic::Ordering;
        self.slots
            .lock()
            .expect("device slot map lock poisoned")
            .iter()
            .any(|((tr, _), slot)| {
                *tr == TransportKind::Ble && slot.busy_printing.load(Ordering::Acquire)
            })
    }

    pub(crate) fn discovery_log(&self) -> &Arc<Mutex<DiscoveryLogTracker>> {
        &self.discovery_log
    }

    pub(crate) fn enter_write_activity(&self) -> WriteActivityGuard {
        WriteActivityGuard::enter(self.active_writes.clone(), self.runtime_status.clone())
    }

    pub(crate) fn slot_for(&self, transport: TransportKind, device_key: &str) -> Arc<DeviceSlot> {
        let mut map = self.slots.lock().expect("device slot map lock poisoned");
        map.entry((transport, device_key.to_owned()))
            .or_insert_with(|| Arc::new(DeviceSlot::default()))
            .clone()
    }

    pub(crate) fn update_active_job(&self, snapshot: ActiveJobSnapshot) {
        self.active_jobs
            .lock()
            .expect("active jobs lock poisoned")
            .insert(snapshot.job_id.clone(), snapshot);
    }

    fn clear_active_job(&self, job_id: &str) {
        self.active_jobs
            .lock()
            .expect("active jobs lock poisoned")
            .remove(job_id);
    }

    /// Snapshots of jobs currently executing on this agent (for `agent.hello.active_jobs`).
    pub fn active_job_snapshots(&self) -> Vec<ActiveJobSnapshot> {
        let mut list: Vec<ActiveJobSnapshot> = self
            .active_jobs
            .lock()
            .expect("active jobs lock poisoned")
            .values()
            .cloned()
            .collect();
        list.sort_by(|a, b| a.job_id.cmp(&b.job_id));
        self.redact_active_jobs(list)
    }

    /// Recent hardware outcomes observed locally (for `agent.hello.recent_outcomes`).
    pub fn recent_job_outcomes(&self) -> Vec<RecentJobOutcome> {
        self.redact_recent_outcomes(self.journal.recent_outcomes())
    }

    /// Enumerates and filters attached USB devices against the immutable hardware gate and
    /// active whitelist catalog. Non-whitelisted devices are never opened or returned.
    pub async fn list_devices(&self) -> UsbResult<Vec<IdentifiedDevice>> {
        let summaries = match self.backend.enumerate().await {
            Ok(list) => list,
            Err(err) => {
                self.discovery_log
                    .lock()
                    .expect("discovery log lock poisoned")
                    .record_usb_error(&err.to_string());
                return Err(err);
            }
        };
        let catalog = self.catalog.current();
        let mut identified = Vec::new();
        let mut rejected = Vec::new();
        for summary in &summaries {
            match diagnose_usb_device(&catalog, summary) {
                Ok(dev) => identified.push(dev),
                Err(reason) => rejected.push((summary, reason)),
            }
        }
        identified.sort_by(|a, b| a.summary.device_key.cmp(&b.summary.device_key));
        self.discovery_log
            .lock()
            .expect("discovery log lock poisoned")
            .record_usb_scan(&identified, &rejected);
        Ok(identified)
    }

    /// Enumerates paired Bluetooth Classic printers filtered by SPP + whitelist catalog.
    pub async fn list_bt_devices(&self) -> Vec<IdentifiedBtDevice> {
        bt_ops::list_bt_devices(self).await
    }

    /// Enumerates paired and bounded-scan BLE GATT printers filtered by whitelist catalog.
    pub async fn list_ble_devices(&self) -> Vec<IdentifiedBleDevice> {
        ble_ops::list_ble_devices(self).await
    }

    /// Executes a strictly read-only status probe on a whitelisted USB, Bluetooth Classic, or BLE
    /// device.
    ///
    /// Immediately returns [`ErrorCode::DeviceBusyPrinting`] without touching the device if a
    /// print job currently holds the device lock.
    pub async fn probe(&self, req: &DeviceProbeRequest) -> DeviceProbeResult {
        if !self.check_device_selected("device.probe", req.transport, &req.device_key) {
            return probe_err(
                &req.device_key,
                ErrorCode::DeviceNotSelected,
                "设备未选中，已拒绝操作",
            );
        }
        let result = match req.transport {
            TransportKind::Usb => usb_ops::probe_usb(self, req).await,
            TransportKind::BtClassic => bt_ops::probe_bt(self, req).await,
            TransportKind::Ble => ble_ops::probe_ble(self, req).await,
            TransportKind::WifiDirect => wifi_ops::probe_wifi(self, req).await,
        };
        if result.ok {
            agent_info!(
                "probe",
                "设备探测成功 transport={} device={} model={} format={:?}",
                req.transport,
                req.device_key,
                result.model_hint.as_deref().unwrap_or("-"),
                result.status_format
            );
        } else {
            agent_warn!(
                "probe",
                "设备探测失败 transport={} device={} error_code={:?} editor_lite={} reason={}",
                req.transport,
                req.device_key,
                result.error_code,
                result.editor_lite,
                result.error_message.as_deref().unwrap_or("未知错误")
            );
        }
        result
    }

    /// Executes a dispatched print job against a whitelisted USB or Bluetooth Classic device.
    ///
    /// Verifies payload integrity, enforces per-device exclusivity, persists `writing_started`
    /// to [`WriteJournal`] before byte 0 leaves the host, and reports exact `confirmed_pages` /
    /// `transmitted_pages` on every outcome.
    pub async fn execute_job(
        &self,
        dispatch: &JobDispatch,
        payload: &[u8],
        progress_tx: Option<mpsc::UnboundedSender<JobProgress>>,
    ) -> JobResult {
        agent_info!(
            "job",
            "开始执行作业 job_id={} device={} transport={} model={} adapter={} total_pages={} payload_bytes={}",
            dispatch.job_id,
            dispatch.device_key,
            dispatch.transport,
            dispatch.model,
            dispatch.adapter,
            dispatch.total_pages,
            payload.len()
        );
        let result = self.execute_job_inner(dispatch, payload, progress_tx).await;
        match result.outcome {
            JobOutcome::Completed => {
                agent_info!(
                    "job",
                    "作业完成 job_id={} device={} outcome=completed confirmed={}/{}",
                    result.job_id,
                    result.device_key,
                    result.confirmed_pages,
                    result.total_pages
                );
            }
            JobOutcome::PreStartFailed => {
                agent_warn!(
                    "job",
                    "作业失败（未开始写入） job_id={} device={} outcome=pre_start_failed busy={} error_code={:?} reason={}",
                    result.job_id,
                    result.device_key,
                    result.busy,
                    result.error_code,
                    result.message.as_deref().unwrap_or("-")
                );
            }
            JobOutcome::Uncertain => {
                agent_error!(
                    "job",
                    "作业失败（写入后状态不确定） job_id={} device={} outcome=uncertain confirmed={} transmitted={:?} total={} error_code={:?} reason={}",
                    result.job_id,
                    result.device_key,
                    result.confirmed_pages,
                    result.transmitted_pages,
                    result.total_pages,
                    result.error_code,
                    result.message.as_deref().unwrap_or("-")
                );
            }
        }
        result
    }

    async fn execute_job_inner(
        &self,
        dispatch: &JobDispatch,
        payload: &[u8],
        progress_tx: Option<mpsc::UnboundedSender<JobProgress>>,
    ) -> JobResult {
        if self.is_setup_draining() {
            return job_pre_start_err(dispatch, true, ErrorCode::AgentBusy, "代理正在停止", None);
        }
        if !self.check_device_selected("job.dispatch", dispatch.transport, &dispatch.device_key) {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::DeviceNotSelected,
                "设备未选中，已拒绝操作",
                None,
            );
        }
        if payload.len() > MAX_PAYLOAD_BYTES || dispatch.payload_bytes > MAX_PAYLOAD_BYTES {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::PayloadTooLarge,
                "任务数据超出大小限制",
                None,
            );
        }
        if payload.len() != dispatch.payload_bytes {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::PayloadInvalid,
                "任务数据长度不符",
                None,
            );
        }
        if !verify_sha256_hex(payload, &dispatch.payload_sha256) {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::PayloadChecksumMismatch,
                "任务数据校验失败",
                None,
            );
        }
        if self.journal.has_started(&dispatch.job_id) {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::InvalidRequest,
                "任务已开始写入，请核对",
                None,
            );
        }

        let slot = self.slot_for(dispatch.transport, &dispatch.device_key);
        let Ok(_lock_guard) = slot.lock.try_lock() else {
            return job_pre_start_err(
                dispatch,
                true,
                ErrorCode::DeviceBusyPrinting,
                "设备正在执行其他任务",
                None,
            );
        };
        let Some(_conc_permit) =
            self.try_acquire_concurrency(dispatch.transport, &dispatch.device_key)
        else {
            return job_pre_start_err(dispatch, true, ErrorCode::AgentBusy, "代理繁忙", None);
        };
        let _printing_guard = PrintingFlagGuard::new(slot.clone());
        let _write_guard = self.enter_write_activity();

        let result = match dispatch.transport {
            TransportKind::Usb => {
                usb_ops::execute_usb_job(self, &slot, dispatch, payload, progress_tx.as_ref()).await
            }
            TransportKind::BtClassic => {
                bt_ops::execute_bt_job(self, &slot, dispatch, payload, progress_tx.as_ref()).await
            }
            TransportKind::Ble => {
                ble_ops::execute_ble_job(self, &slot, dispatch, payload, progress_tx.as_ref()).await
            }
            TransportKind::WifiDirect => {
                wifi_ops::execute_wifi_job(self, &slot, dispatch, payload, progress_tx.as_ref())
                    .await
            }
        };

        self.clear_active_job(&dispatch.job_id);
        if result.outcome != JobOutcome::PreStartFailed {
            let _ = self.journal.record_outcome(RecentJobOutcome {
                job_id: result.job_id.clone(),
                transport: Some(dispatch.transport),
                device_key: result.device_key.clone(),
                outcome: result.outcome,
                confirmed_pages: result.confirmed_pages,
                transmitted_pages: result.transmitted_pages,
                total_pages: result.total_pages,
                message: result.message.clone(),
                final_raw_status_b64: result.final_raw_status_b64.clone(),
                finished_at: unix_now(),
            });
        }
        result
    }

    /// Executes an Epson USB or Wi-Fi Direct tape feed / feed-and-cut request.
    pub async fn tape_feed(&self, req: &DeviceTapeFeedRequest) -> DeviceTapeFeedResult {
        if !self.check_device_selected("device.tape_feed", req.transport, &req.device_key) {
            return tape_feed_err(
                &req.device_key,
                ErrorCode::DeviceNotSelected,
                "设备未选中，已拒绝操作",
            );
        }
        let res = match req.transport {
            TransportKind::WifiDirect => wifi_ops::tape_feed_wifi(self, req).await,
            _ => usb_ops::tape_feed(self, req).await,
        };
        if !res.ok {
            agent_warn!(
                "device",
                "进带操作失败 device={} cut={} error_code={:?} reason={}",
                req.device_key,
                req.cut,
                res.error_code,
                res.error_message.as_deref().unwrap_or("-")
            );
        }
        res
    }

    /// Executes an Epson USB or Wi-Fi Direct persistent device-settings read or write request (`U`/`f`/`w`).
    pub async fn device_settings(&self, req: &DeviceSettingsRequest) -> DeviceSettingsResult {
        if !self.check_device_selected("device.settings", req.transport, &req.device_key) {
            return settings_err(
                &req.device_key,
                ErrorCode::DeviceNotSelected,
                "设备未选中，已拒绝操作",
            );
        }
        let res = match req.transport {
            TransportKind::WifiDirect => wifi_ops::device_settings_wifi(self, req).await,
            _ => usb_ops::device_settings(self, req).await,
        };
        if !res.ok {
            agent_warn!(
                "device",
                "设备设置操作失败 device={} error_code={:?} reason={}",
                req.device_key,
                res.error_code,
                res.error_message.as_deref().unwrap_or("-")
            );
        }
        res
    }

    /// Switches a whitelisted Brother USB device out of Editor Lite (Mass Storage) mode.
    pub async fn switch_editor_lite(
        &self,
        req: &SwitchEditorLiteRequest,
    ) -> SwitchEditorLiteResult {
        if !self.check_device_selected(
            "device.switch_editor_lite",
            TransportKind::Usb,
            &req.device_key,
        ) {
            return SwitchEditorLiteResult {
                device_key: req.device_key.clone(),
                ok: false,
                new_device_key: None,
                error_code: Some(ErrorCode::DeviceNotSelected),
                error_message: Some("设备未选中，已拒绝操作".into()),
            };
        }
        let res = usb_ops::switch_editor_lite(self, req).await;
        if res.ok {
            if let Some(ref new_key) = res.new_device_key {
                self.record_editor_lite_key_transition(&req.device_key, new_key)
                    .await;
                agent_info!(
                    "usb",
                    "精简模式切换成功 device={} new_device={new_key}",
                    req.device_key
                );
            } else {
                agent_warn!(
                    "usb",
                    "精简模式切换后未能唯一对应新设备，原设备保持已选离线，请重新运行 lp-agent setup device={}",
                    req.device_key
                );
            }
        } else {
            agent_warn!(
                "usb",
                "精简模式切换失败 device={} error_code={:?} reason={}",
                req.device_key,
                res.error_code,
                res.error_message.as_deref().unwrap_or("-")
            );
        }
        res
    }

    /// Sends a device cancel command (e.g. Brother QL2 `661 * 0x00 + ESC i CAN`).
    pub async fn cancel_device(&self, req: &DeviceCancelRequest) -> DeviceCancelResult {
        if !self.check_device_selected("device.cancel", req.transport, &req.device_key) {
            return cancel_err(
                &req.device_key,
                ErrorCode::DeviceNotSelected,
                "设备未选中，已拒绝操作",
            );
        }
        match req.transport {
            TransportKind::Usb => usb_ops::cancel_device(self, req).await,
            TransportKind::BtClassic => bt_ops::cancel_bt(self, req).await,
            TransportKind::WifiDirect => wifi_ops::cancel_wifi(self, req).await,
            TransportKind::Ble => cancel_err(
                &req.device_key,
                ErrorCode::UnsupportedOperation,
                "当前传输暂不支持取消指令",
            ),
        }
    }
}

#[cfg(test)]
use lp_agent_proto::{TransportPlan, VENDOR_BROTHER};
#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bt_tests.rs"]
mod bt_tests;

#[cfg(test)]
#[path = "ble_tests.rs"]
mod ble_tests;

#[cfg(test)]
#[path = "usb_families_tests.rs"]
mod usb_families_tests;

#[cfg(test)]
#[path = "concurrency_tests.rs"]
mod concurrency_tests;

#[cfg(test)]
#[path = "wifi_tests.rs"]
pub(crate) mod wifi_tests;

#[cfg(test)]
#[path = "brother_parity_tests.rs"]
mod brother_parity_tests;

#[cfg(test)]
#[path = "wifi_pvc_parity_tests.rs"]
mod wifi_pvc_parity_tests;

#[cfg(test)]
#[path = "ql_dt_parity_tests.rs"]
mod ql_dt_parity_tests;
