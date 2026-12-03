//! Device selection store integration and runtime filtering hooks for [`DeviceManager`].

use crate::{
    agent_info, agent_warn,
    identify::diagnose_usb_device,
    selection::{SelectedDeviceEntry, SelectedDevicesStore, canonical_selection_key},
    session::{
        DeviceManager, PrintingFlagGuard, ble_ops, bt_ops, format_usb_recognized,
        format_usb_rejected, usb_ops, wifi_ops,
    },
    usb::{UsbError, UsbHotplugEvent, UsbResult},
};
use lp_agent_proto::{
    ActiveJobSnapshot, AgentDeviceEvent, AgentInventory, AgentSelectionSnapshot,
    AgentSelectionState, DeviceEventKind, ErrorCode, MAX_PAYLOAD_BYTES, RecentJobOutcome,
    ReportedDevice, TransportKind, build_wifi_direct_device_key,
};
use std::{path::Path, sync::Arc, time::Duration};

impl DeviceManager {
    /// Returns a combined, deterministically ordered list of all whitelisted USB, Bluetooth
    /// Classic, BLE, and active Wi-Fi Direct devices (unfiltered; used by local CLI & setup).
    pub async fn list_all_discovered_devices(&self) -> UsbResult<Vec<ReportedDevice>> {
        let mut devices: Vec<ReportedDevice> = self
            .list_devices()
            .await?
            .into_iter()
            .map(|dev| dev.to_reported_device(true))
            .collect();
        for bt_dev in self.list_bt_devices().await {
            devices.push(bt_dev.to_reported_device());
        }
        for ble_dev in self.list_ble_devices().await {
            devices.push(ble_dev.to_reported_device());
        }
        if self.is_wifi_feature_active() {
            devices.extend(wifi_ops::list_wifi_devices_unfiltered(self).await);
        }
        devices.sort_by(|a, b| {
            a.transport
                .cmp(&b.transport)
                .then_with(|| a.device_key.cmp(&b.device_key))
        });
        Ok(devices)
    }

    /// Returns a combined, deterministically ordered list of reportable devices after applying
    /// the active local device selection filter.
    pub async fn list_all_reported_devices(&self) -> UsbResult<Vec<ReportedDevice>> {
        if let Some(store) = &self.selection
            && !store.has_selected_devices()
        {
            store.log_empty_selection_once();
            return Ok(Vec::new());
        }
        let discovered = self.list_all_discovered_devices().await?;
        Ok(self.filter_reported_devices(discovered))
    }

    /// Builds an [`AgentInventory`] snapshot for `agent.inventory`.
    pub async fn inventory(&self) -> UsbResult<AgentInventory> {
        Ok(AgentInventory {
            devices: self.list_all_reported_devices().await?,
        })
    }

    /// Reads the single authoritative versioned selection snapshot from disk under
    /// `StateMutationLock` (refreshing in-memory selection state) for `agent.selection_snapshot`.
    pub fn load_selection_snapshot(&self) -> AgentSelectionSnapshot {
        match &self.selection {
            Some(store) => store.load_authoritative_snapshot(),
            None => AgentSelectionSnapshot::default(),
        }
    }

    /// Reloads the authoritative selection snapshot from disk and returns `Some(snapshot)` iff
    /// the on-disk selection version differs from `last_sent_version`.
    pub fn reload_selection_if_changed(
        &self,
        last_sent_version: u64,
    ) -> Option<AgentSelectionSnapshot> {
        self.selection.as_ref()?;
        let snap = self.load_selection_snapshot();
        (snap.selection_version != last_sent_version).then_some(snap)
    }

    /// Builds the explicit three-state local selection snapshot from the authoritative on-disk
    /// state, or `AgentSelectionState::Unknown` when running without a selection store.
    pub fn selection_state(&self) -> AgentSelectionState {
        self.load_selection_snapshot().selection
    }

    /// Returns all persisted explicit cancellation records waiting for platform acknowledgement,
    /// read fresh from the authoritative on-disk snapshot when file-backed.
    pub fn pending_selection_cancellations(&self) -> Vec<lp_agent_proto::SelectionCancellation> {
        self.load_selection_snapshot().pending_cancellations
    }

    /// Removes explicit cancellation records confirmed by `platform.cancellation_ack`.
    pub fn acknowledge_selection_cancellations(&self, cancellation_ids: &[String]) {
        if let Some(store) = &self.selection
            && let Err(err) = store.acknowledge_cancellations(cancellation_ids)
        {
            agent_warn!(
                "selection",
                "清理已确认的取消记录失败 count={} reason={err}",
                cancellation_ids.len()
            );
        }
    }

    /// Redacts `transport`, `device_key`, `final_raw_status_b64`, and free-text `message` from
    /// any `RecentJobOutcome` whose `(transport, device_key)` is not currently selected (including
    /// legacy records missing `transport`), keeping only `job_id`, `outcome`, page counts, and
    /// `finished_at` for platform job reconciliation.
    pub(crate) fn redact_recent_outcomes(
        &self,
        outcomes: Vec<RecentJobOutcome>,
    ) -> Vec<RecentJobOutcome> {
        let Some(store) = &self.selection else {
            return outcomes;
        };
        outcomes
            .into_iter()
            .map(|mut o| {
                let selected = o
                    .transport
                    .is_some_and(|tr| store.is_selected(tr, &o.device_key));
                if !selected {
                    o.transport = None;
                    o.device_key.clear();
                    o.final_raw_status_b64 = None;
                    o.message = None;
                }
                o
            })
            .collect()
    }

    /// Redacts device identifiers from any active-job snapshot whose `(transport, device_key)` is
    /// not currently selected (fail-closed when `transport` is absent).
    pub(crate) fn redact_active_jobs(
        &self,
        jobs: Vec<ActiveJobSnapshot>,
    ) -> Vec<ActiveJobSnapshot> {
        let Some(store) = &self.selection else {
            return jobs;
        };
        jobs.into_iter()
            .map(|mut j| {
                let selected = j
                    .transport
                    .is_some_and(|tr| store.is_selected(tr, &j.device_key));
                if !selected {
                    j.device_key.clear();
                    j.transport = None;
                    j.adapter_id = None;
                }
                j
            })
            .collect()
    }

    /// Attaches a [`SelectedDevicesStore`] to enforce G2 selected-only reporting and request
    /// gating for this device manager.
    pub fn with_selection_store(mut self, store: Arc<SelectedDevicesStore>) -> Self {
        self.selection = Some(store);
        self
    }

    /// Opens `{state_dir}/selected_devices.json` (falling back to an empty selection when absent
    /// or unreadable) and enforces selected-only reporting and request gating.
    pub fn with_selection_state_dir(self, state_dir: &Path) -> Self {
        self.with_selection_store(Arc::new(SelectedDevicesStore::open_or_empty(state_dir)))
    }

    /// Returns `true` when strict device-selection filtering is active on this manager.
    pub fn is_selection_enforced(&self) -> bool {
        self.selection.is_some()
    }

    /// Returns `true` when the agent has at least one selected device configured (or when running
    /// unfiltered in standalone CLI / unit-test mode).
    pub fn is_selection_configured(&self) -> bool {
        self.selection
            .as_ref()
            .is_none_or(|store| store.has_selected_devices())
    }

    /// Returns `true` when background Wi-Fi Direct scanning should run (either unfiltered or at
    /// least one Wi-Fi Direct device is selected).
    pub fn should_run_bg_wifi_scan(&self) -> bool {
        self.selection
            .as_ref()
            .is_none_or(|store| store.has_selected_transport(TransportKind::WifiDirect))
    }

    /// Returns `true` when `(transport, device_key)` is permitted by the active selection filter.
    pub fn is_device_selected(&self, transport: TransportKind, device_key: &str) -> bool {
        self.selection
            .as_ref()
            .is_none_or(|store| store.is_selected(transport, device_key))
    }

    /// Filters a list of discovered devices down to only selected ones whose hardware/network
    /// identity matches the persisted selection entry, logging a hint when empty or rejecting
    /// identity mismatches.
    pub(crate) fn filter_reported_devices(
        &self,
        devices: Vec<ReportedDevice>,
    ) -> Vec<ReportedDevice> {
        let Some(store) = &self.selection else {
            return devices;
        };
        if !store.has_selected_devices() {
            store.log_empty_selection_once();
            return Vec::new();
        }
        let mut out = Vec::with_capacity(devices.len());
        for dev in devices {
            match store.check_reported_device(&dev) {
                Ok(()) => out.push(dev),
                Err(true) => {
                    agent_warn!(
                        "selection",
                        "拒绝上报身份不匹配的设备 transport={} device={} model={:?} serial={:?}",
                        dev.transport,
                        dev.device_key,
                        dev.model,
                        dev.serial
                    );
                }
                Err(false) => {
                    store.log_unselected_discovered_once(dev.transport, &dev.device_key);
                }
            }
        }
        out
    }

    /// Checks whether a live discovered device is both selected AND consistent with its persisted
    /// hardware/network identity anchors before allowing a platform operation.
    pub(crate) fn check_reported_device_identity(
        &self,
        op: &str,
        dev: &ReportedDevice,
    ) -> Result<(), (ErrorCode, String)> {
        let Some(store) = &self.selection else {
            return Ok(());
        };
        match store.check_reported_device(dev) {
            Ok(()) => Ok(()),
            Err(true) => {
                agent_warn!(
                    "selection",
                    "拒绝身份不匹配的设备请求 op={op} transport={} device={} model={:?} serial={:?}",
                    dev.transport,
                    dev.device_key,
                    dev.model,
                    dev.serial
                );
                Err((
                    ErrorCode::ModelMismatch,
                    "设备身份与本地选择记录不匹配".into(),
                ))
            }
            Err(false) => {
                SelectedDevicesStore::log_rejected_request(op, dev.transport, &dev.device_key);
                Err((
                    ErrorCode::DeviceNotSelected,
                    "设备未选中，已拒绝操作".into(),
                ))
            }
        }
    }

    /// Checks whether a platform operation targeting `(transport, device_key)` is allowed; logs a
    /// warning when rejected.
    pub(crate) fn check_device_selected(
        &self,
        op: &str,
        transport: TransportKind,
        device_key: &str,
    ) -> bool {
        if self.is_device_selected(transport, device_key) {
            true
        } else {
            SelectedDevicesStore::log_rejected_request(op, transport, device_key);
            false
        }
    }

    /// Returns `true` when a live `lp-agent setup` process has marked this agent's state directory
    /// as draining for service pause, meaning the daemon must reject new print dispatches.
    pub fn is_setup_draining(&self) -> bool {
        self.runtime_status
            .as_ref()
            .and_then(|rt| rt.state_dir())
            .is_some_and(crate::runtime_status::is_setup_draining)
    }

    /// Local CLI debugging helper: sends raw bytes verbatim to a whitelisted USB printer.
    ///
    /// Never exposed over `agent-ws/v1` and gated behind an explicit CLI opt-in flag.
    pub async fn send_raw_debug(
        &self,
        device_key: &str,
        data: &[u8],
        timeout: Duration,
    ) -> UsbResult<usize> {
        self.send_raw_debug_for_transport(TransportKind::Usb, device_key, data, timeout)
            .await
    }

    /// Local CLI debugging helper supporting both USB and Bluetooth Classic transports.
    pub async fn send_raw_debug_for_transport(
        &self,
        transport: TransportKind,
        device_key: &str,
        data: &[u8],
        timeout: Duration,
    ) -> UsbResult<usize> {
        if data.len() > MAX_PAYLOAD_BYTES {
            return Err(UsbError::Io("文件超出大小限制".into()));
        }
        let slot = self.slot_for(transport, device_key);
        let _guard = slot.lock.try_lock().map_err(|_| UsbError::Busy)?;
        let _printing = PrintingFlagGuard::new(slot.clone());

        match transport {
            TransportKind::Usb => {
                usb_ops::send_raw_usb_debug(self, device_key, data, timeout).await
            }
            TransportKind::BtClassic => bt_ops::send_raw_bt_debug(self, device_key, data, timeout)
                .await
                .map_err(|err| UsbError::Io(err.to_string())),
            TransportKind::Ble => ble_ops::send_raw_ble_debug(self, device_key, data, timeout)
                .await
                .map_err(|err| UsbError::Io(err.to_string())),
            TransportKind::WifiDirect => Err(UsbError::Io("无线直连暂不支持原始调试发送".into())),
        }
    }

    /// Returns a reference to the attached [`SelectedDevicesStore`], if selection filtering is active.
    pub(crate) fn selection_store(&self) -> Option<&Arc<SelectedDevicesStore>> {
        self.selection.as_ref()
    }

    /// Returns the persisted selection entry for `(transport, device_key)` when selection is active.
    pub(crate) fn selected_entry(
        &self,
        transport: TransportKind,
        device_key: &str,
    ) -> Option<SelectedDeviceEntry> {
        self.selection
            .as_ref()
            .and_then(|store| store.entry_for(transport, device_key))
    }

    /// Verifies that a platform Wi-Fi Direct control request (`wifi.set_credential`,
    /// `wifi.clear_credential`, `wifi.disconnect`) supplies a non-empty network SSID that matches
    /// every locally recorded network identity for `device_key`, preventing the platform from
    /// steering a selected key onto an arbitrary SSID or omitting SSID to skip identity checks.
    pub(crate) fn verify_wifi_identity_binding(
        &self,
        op: &str,
        device_key: &str,
        requested_ssid: &str,
        require_known_binding: bool,
    ) -> Result<(), (ErrorCode, String)> {
        let key = device_key.trim();
        let ssid = requested_ssid;
        if ssid.trim().is_empty() {
            agent_warn!(
                "wifi",
                "拒绝平台请求：缺少无线网络名称 op={op} device={key}"
            );
            return Err((ErrorCode::InvalidRequest, "无线网络名称不能为空".into()));
        }
        let is_bssid_key = key.len() == 12 && key.bytes().all(|b| b.is_ascii_hexdigit());

        if !is_bssid_key {
            let expected = build_wifi_direct_device_key(None, ssid);
            let matches_derived = expected.as_deref().is_some_and(|derived| {
                canonical_selection_key(TransportKind::WifiDirect, derived)
                    == canonical_selection_key(TransportKind::WifiDirect, key)
            });
            if !matches_derived {
                agent_warn!(
                    "wifi",
                    "拒绝平台请求：无 BSSID 设备键与无线网络名称不匹配 op={op} device={key}"
                );
                return Err((
                    ErrorCode::InvalidRequest,
                    "设备标识与无线网络名称不匹配".into(),
                ));
            }
        }

        let tracked_ssid = self
            .wifi_state()
            .lock()
            .expect("wifi state lock poisoned")
            .get_identified(key)
            .map(|d| d.ssid);
        let secret_ssid = self
            .wifi_pool()
            .secrets()
            .list_persisted_devices()
            .into_iter()
            .find(|r| {
                canonical_selection_key(TransportKind::WifiDirect, &r.device_key)
                    == canonical_selection_key(TransportKind::WifiDirect, key)
            })
            .map(|r| r.ssid);
        let selected_ssid = self
            .selected_entry(TransportKind::WifiDirect, key)
            .and_then(|e| e.identity.ssid.or(e.label))
            .filter(|s| !s.trim().is_empty());
        let slot_ssid = self.wifi_pool().tracked_slot_ssid(key);

        let known_ssids: Vec<&str> = [
            tracked_ssid.as_deref(),
            secret_ssid.as_deref(),
            selected_ssid.as_deref(),
            slot_ssid.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect();

        if let Some(mismatch) = known_ssids.iter().copied().find(|known| *known != ssid) {
            agent_warn!(
                "wifi",
                "拒绝平台请求：无线网络名称与本地绑定不一致 op={op} device={key} expected={mismatch} got={ssid}"
            );
            return Err((
                ErrorCode::ModelMismatch,
                "无线网络名称与本地记录不一致".into(),
            ));
        }
        if require_known_binding && self.is_selection_enforced() && known_ssids.is_empty() {
            agent_warn!(
                "wifi",
                "拒绝平台请求：本地缺少该设备的无线网络绑定记录 op={op} device={key}"
            );
            return Err((
                ErrorCode::DeviceNotSelected,
                "设备缺少本地网络绑定，请重跑引导".into(),
            ));
        }
        Ok(())
    }

    /// Logs one line when a newly plugged unselected device is skipped on hotplug.
    pub(crate) fn note_unselected_hotplug(&self, transport: TransportKind, device_key: &str) {
        if let Some(store) = &self.selection {
            if !store.has_selected_devices() {
                store.log_empty_selection_once();
            } else {
                store.log_unselected_discovered_once(transport, device_key);
            }
        }
    }

    /// Persists the new USB key and refreshed identity anchors after a selected Brother device
    /// exits Editor Lite mode.
    pub(crate) async fn record_editor_lite_key_transition(&self, old_key: &str, new_key: &str) {
        if let Some(store) = &self.selection {
            let new_dev = self.list_devices().await.ok().and_then(|list| {
                list.into_iter()
                    .find(|d| d.summary.device_key == new_key)
                    .map(|d| d.to_reported_device(true))
            });
            store.record_key_transition_with_device(
                TransportKind::Usb,
                old_key,
                new_key,
                new_dev.as_ref(),
            );
        }
    }

    /// Converts a local USB hotplug event into a platform [`AgentDeviceEvent`], suppressing
    /// events for unselected devices or devices whose identity conflicts with selection records.
    pub(crate) fn hotplug_to_reported_event(
        &self,
        event: UsbHotplugEvent,
    ) -> Option<AgentDeviceEvent> {
        match event {
            UsbHotplugEvent::Attached(summary) => {
                let catalog = self.catalog().current();
                match diagnose_usb_device(&catalog, &summary) {
                    Ok(identified) => {
                        let reported = identified.to_reported_device(true);
                        if let Some(store) = &self.selection {
                            match store.check_reported_device(&reported) {
                                Ok(()) => {}
                                Err(true) => {
                                    agent_warn!(
                                        "selection",
                                        "USB 热插拔设备身份与选择记录不匹配，拒绝上报 device={} model={:?} serial={:?}",
                                        reported.device_key,
                                        reported.model,
                                        reported.serial
                                    );
                                    return None;
                                }
                                Err(false) => {
                                    self.note_unselected_hotplug(
                                        TransportKind::Usb,
                                        &reported.device_key,
                                    );
                                    return None;
                                }
                            }
                        }
                        agent_info!(
                            "usb",
                            "USB 热插拔接入 {}",
                            format_usb_recognized(&identified)
                        );
                        Some(AgentDeviceEvent {
                            kind: DeviceEventKind::Attached,
                            device_key: identified.summary.device_key.clone(),
                            transport: TransportKind::Usb,
                            device: Some(reported),
                        })
                    }
                    Err(reason) => {
                        agent_info!(
                            "usb",
                            "USB 热插拔设备未识别 {}",
                            format_usb_rejected(&summary, &reason)
                        );
                        None
                    }
                }
            }
            UsbHotplugEvent::Detached { device_key } => {
                if !self.is_device_selected(TransportKind::Usb, &device_key) {
                    return None;
                }
                agent_info!("usb", "USB 热插拔断开 key={device_key}");
                Some(AgentDeviceEvent {
                    kind: DeviceEventKind::Detached,
                    device_key,
                    transport: TransportKind::Usb,
                    device: None,
                })
            }
        }
    }

    /// Attaches a local runtime status tracker writing `{state_dir}/runtime_status.json`.
    pub fn with_runtime_status_dir(mut self, state_dir: &std::path::Path) -> Self {
        self.runtime_status = Some(Arc::new(crate::runtime_status::RuntimeStatusTracker::new(
            state_dir,
        )));
        self
    }

    /// Refreshes `updated_at` in `{state_dir}/runtime_status.json` so long-running print jobs
    /// keep their live status timestamp current.
    pub fn refresh_runtime_status(&self) {
        if let Some(ref tracker) = self.runtime_status {
            tracker.refresh();
        }
    }

    /// Clears `{state_dir}/runtime_status.json` during clean daemon shutdown.
    pub fn clear_runtime_status(&self) {
        if let Some(ref tracker) = self.runtime_status {
            tracker.clear();
        }
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod selection_tests;

#[cfg(test)]
#[path = "selection_b8_tests.rs"]
mod selection_b8_tests;
