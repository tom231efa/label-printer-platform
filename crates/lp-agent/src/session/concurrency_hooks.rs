//! Concurrency capability refresh and permit acquisition for [`DeviceManager`].

use super::{
    DeviceManager,
    concurrency::{ConcurrencyPermit, build_capabilities_with_wifi},
    wifi_ops,
};
use crate::{bt::BtClassicDeviceSummary, wifi::uplink::reported_adapter_id_for_device};
use lp_agent_proto::{AgentCapabilities, TransportKind};
use std::sync::atomic::Ordering;

impl DeviceManager {
    /// Refreshes local Bluetooth and Wi-Fi Direct adapter state and recomputes runtime
    /// concurrency capabilities. Returns `(capabilities, changed)`.
    pub async fn refresh_capabilities(&self) -> (AgentCapabilities, bool) {
        self.refresh_capabilities_inner(self.is_wifi_feature_active())
            .await
    }

    /// Computes runtime capabilities excluding Wi-Fi Direct (used for the initial `agent.hello`
    /// before `platform.welcome.features` confirms `"wifi_direct"` support).
    pub(crate) async fn refresh_capabilities_without_wifi(&self) -> (AgentCapabilities, bool) {
        self.refresh_capabilities_inner(false).await
    }

    async fn refresh_capabilities_inner(&self, include_wifi: bool) -> (AgentCapabilities, bool) {
        let adapters = if self.bt_backend.is_supported() {
            match self.bt_backend.enumerate_adapters().await {
                Ok(list) => {
                    *self.bt_adapters.lock().expect("bt adapters lock poisoned") = list.clone();
                    list
                }
                Err(_) => self
                    .bt_adapters
                    .lock()
                    .expect("bt adapters lock poisoned")
                    .clone(),
            }
        } else {
            Vec::new()
        };
        let wifi_assessment = if include_wifi {
            wifi_ops::assess_wifi_host(self).await
        } else {
            None
        };
        let caps = build_capabilities_with_wifi(
            &self.supported_transports(),
            &adapters,
            wifi_assessment.as_ref(),
            &self.config.concurrency_overrides,
            cfg!(windows),
        );
        let changed = self.limiter.update_capabilities(caps.clone());
        (caps, changed)
    }

    /// Recomputes capabilities from the latest authoritative Wi-Fi permit snapshot without
    /// blocking on fresh BT adapter enumeration or re-running `inspect_host()`.
    pub fn refresh_capabilities_from_permit(&self) -> (AgentCapabilities, bool) {
        let adapters = self
            .bt_adapters
            .lock()
            .expect("bt adapters lock poisoned")
            .clone();
        let wifi_assessment = wifi_ops::sync_wifi_state_from_permit(self);
        let caps = build_capabilities_with_wifi(
            &self.supported_transports(),
            &adapters,
            wifi_assessment.as_ref(),
            &self.config.concurrency_overrides,
            cfg!(windows),
        );
        let changed = self.limiter.update_capabilities(caps.clone());
        (caps, changed)
    }

    /// Returns the most recently computed concurrency capabilities snapshot.
    pub fn current_capabilities(&self) -> AgentCapabilities {
        self.limiter.current_capabilities()
    }

    pub(crate) fn record_bt_device_adapters(&self, paired: &[BtClassicDeviceSummary]) {
        let mut map = self
            .bt_device_adapters
            .lock()
            .expect("bt device adapters lock poisoned");
        for dev in paired {
            map.insert(dev.device_key.to_ascii_uppercase(), dev.adapter_id.clone());
        }
    }

    pub(crate) fn known_adapter_id(
        &self,
        transport: TransportKind,
        device_key: &str,
    ) -> Option<String> {
        match transport {
            TransportKind::BtClassic => self
                .bt_device_adapters
                .lock()
                .expect("bt device adapters lock poisoned")
                .get(&device_key.to_ascii_uppercase())
                .cloned()
                .flatten(),
            TransportKind::WifiDirect => {
                if !self.has_wifi_direct() {
                    return None;
                }
                let connected = self.wifi_pool().connected_nic_for_device(device_key);
                let eligible = self
                    .wifi_state()
                    .lock()
                    .expect("wifi state lock poisoned")
                    .last_assessment()
                    .map(|a| a.eligible_nic_ids)
                    .unwrap_or_default();
                reported_adapter_id_for_device(&eligible, connected.as_deref())
            }
            TransportKind::Usb | TransportKind::Ble => None,
        }
    }

    /// Returns true if the target device is currently executing a print job on this agent.
    pub(crate) fn is_device_busy_printing(
        &self,
        transport: TransportKind,
        device_key: &str,
    ) -> bool {
        let slot = self.slot_for(transport, device_key);
        slot.busy_printing.load(Ordering::Acquire)
    }

    /// Fast non-mutating check whether the agent has concurrency capacity for `(transport, device_key)`.
    pub(crate) fn has_concurrency_capacity(
        &self,
        transport: TransportKind,
        device_key: &str,
    ) -> bool {
        let adapter_id = self.known_adapter_id(transport, device_key);
        self.limiter.has_capacity(transport, adapter_id.as_deref())
    }

    pub(crate) fn try_acquire_concurrency(
        &self,
        transport: TransportKind,
        device_key: &str,
    ) -> Option<ConcurrencyPermit> {
        let adapter_id = self.known_adapter_id(transport, device_key);
        self.limiter.try_acquire(transport, adapter_id.as_deref())
    }

    pub(crate) fn try_acquire_concurrency_for_adapter(
        &self,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> Option<ConcurrencyPermit> {
        self.limiter.try_acquire(transport, adapter_id)
    }
}
