//! `DeviceManager` Wi-Fi Direct facade methods (state directory setup, uplink hint propagation,
//! startup/shutdown lifecycle, discovery listing, and RPC delegation).

use super::WifiDiscoveryState;
use crate::{
    agent_info, agent_warn,
    session::{DeviceManager, wifi_ops},
    wifi::{
        UplinkHint, WifiCleanupStatus, WifiDirectBackend, pool::WifiConnectionPool,
        secrets::WifiSecretStore, uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    ReportedDevice, WifiClearCredentialRequest, WifiClearCredentialResult, WifiDisconnectRequest,
    WifiDisconnectResult, WifiScanRequest, WifiScanResult, WifiSetCredentialRequest,
    WifiSetCredentialResult,
};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex, atomic::Ordering},
};

impl DeviceManager {
    /// Attaches a pre-built [`WifiConnectionPool`] to this device manager.
    pub fn with_wifi_pool(mut self, pool: WifiConnectionPool, supported: bool) -> Self {
        let threshold = pool.config().offline_miss_threshold;
        self.wifi_pool = pool;
        self.wifi_state = Arc::new(Mutex::new(WifiDiscoveryState::new(threshold)));
        self.wifi_supported = supported;
        self
    }

    /// Attaches a [`WifiDirectBackend`], local credential store, and config to this device manager.
    pub fn with_wifi_backend(
        self,
        backend: Arc<dyn WifiDirectBackend>,
        secrets: Arc<WifiSecretStore>,
        config: WifiDirectConfig,
    ) -> Self {
        let supported = backend.is_supported();
        let pool = WifiConnectionPool::new(backend, secrets, config, UplinkHint::default());
        self.with_wifi_pool(pool, supported)
    }

    /// Attaches a Wi-Fi Direct backend with persistent credentials and configuration kept under
    /// `state_dir`.
    pub fn with_wifi_state_dir(
        self,
        backend: Arc<dyn WifiDirectBackend>,
        state_dir: &Path,
    ) -> Self {
        if !backend.is_supported() {
            return self;
        }
        backend.configure_state_dir(state_dir);
        let secrets = match WifiSecretStore::open(state_dir) {
            Ok(store) => Arc::new(store),
            Err(err) => {
                agent_warn!(
                    "wifi",
                    "打开无线直连凭据库失败，凭据读写已拒绝（仅保留残留网卡恢复能力） reason={err}"
                );
                Arc::new(WifiSecretStore::rejected(err.to_string()))
            }
        };
        let config = WifiDirectConfig::load_effective_or_default(state_dir);
        self.with_wifi_backend(backend, secrets, config)
    }

    /// Strict variant of [`Self::with_wifi_state_dir`] for interactive/scripted setup: returns an
    /// error immediately when the existing `wifi_secrets.json` or state directory fails security
    /// verification instead of continuing with a rejected store.
    pub fn with_wifi_state_dir_checked(
        self,
        backend: Arc<dyn WifiDirectBackend>,
        state_dir: &Path,
    ) -> anyhow::Result<Self> {
        if !backend.is_supported() {
            return Ok(self);
        }
        backend.configure_state_dir(state_dir);
        let secrets = Arc::new(WifiSecretStore::open(state_dir)?);
        let config = WifiDirectConfig::load_effective_or_default(state_dir);
        Ok(self.with_wifi_backend(backend, secrets, config))
    }

    /// Attaches the default Wi-Fi Direct backend of this operating system, with the credential
    /// store and configuration kept under `state_dir`.
    pub fn with_default_wifi(self, state_dir: &Path) -> Self {
        #[cfg(windows)]
        crate::wifi::windows::set_default_state_dir(state_dir.to_path_buf());
        let backend = crate::wifi::default_wifi_backend_for_state_dir(state_dir);
        self.with_wifi_state_dir(backend, state_dir)
    }

    /// Returns `true` when this device manager has an active Wi-Fi Direct backend.
    pub fn has_wifi_direct(&self) -> bool {
        self.wifi_supported
    }

    /// Returns `true` when Wi-Fi Direct is both supported locally and active for the current
    /// platform session (negotiated via `PlatformWelcome.features`, or enabled standalone in tests).
    pub fn is_wifi_feature_active(&self) -> bool {
        self.wifi_supported && self.wifi_feature_active.load(Ordering::Acquire)
    }

    /// Enables or disables Wi-Fi Direct capability/inventory reporting for the current WS session.
    pub fn set_wifi_feature_active(&self, active: bool) {
        self.wifi_feature_active.store(active, Ordering::Release);
    }

    /// Returns a reference to the managed [`WifiConnectionPool`].
    pub fn wifi_pool(&self) -> &WifiConnectionPool {
        &self.wifi_pool
    }

    pub(crate) fn wifi_state(&self) -> &Arc<Mutex<WifiDiscoveryState>> {
        &self.wifi_state
    }

    /// Replaces the current primary uplink hint on the Wi-Fi connection pool.
    pub fn set_wifi_uplink_hint(&self, hint: UplinkHint) {
        {
            let mut state = self.wifi_state.lock().expect("wifi state lock poisoned");
            state.reset_ws_uplink_tracking();
        }
        self.wifi_pool.set_uplink_hint(hint);
    }

    /// Replaces the live platform WebSocket local/peer IPv4 addresses in [`UplinkHint`].
    pub fn update_wifi_ws_uplink(
        &self,
        platform_local_ip: Option<Ipv4Addr>,
        platform_peer_ip: Option<Ipv4Addr>,
    ) {
        self.update_wifi_ws_uplink_addrs(
            platform_local_ip.map(|ip| SocketAddr::new(IpAddr::V4(ip), 0)),
            platform_peer_ip.map(|ip| SocketAddr::new(IpAddr::V4(ip), 0)),
        );
    }

    /// Replaces the live platform WebSocket local/peer socket addresses (preserving IPv6 and
    /// `scope_id`) in [`UplinkHint`], removing stale WS-added addresses while preserving static hints.
    pub fn update_wifi_ws_uplink_addrs(
        &self,
        platform_local_addr: Option<SocketAddr>,
        platform_peer_addr: Option<SocketAddr>,
    ) {
        if !self.wifi_supported {
            return;
        }
        let mut state = self.wifi_state.lock().expect("wifi state lock poisoned");
        let mut hint = self.wifi_pool.uplink_hint();
        state.apply_ws_uplink_addrs(&mut hint, platform_local_addr, platform_peer_addr);
        self.wifi_pool.set_uplink_hint(hint);
    }

    /// Runs permit-gated crash-recovery cleanup for leftover secondary-NIC isolation state.
    pub async fn recover_wifi_on_startup(&self) -> WifiCleanupStatus {
        if !self.wifi_supported {
            return WifiCleanupStatus::Cleaned;
        }
        let should_run = self
            .wifi_state
            .lock()
            .expect("wifi state lock poisoned")
            .take_startup_recovery_needed();
        if !should_run {
            return WifiCleanupStatus::Cleaned;
        }
        let status = self.wifi_pool.recover_on_startup_status().await;
        match &status {
            WifiCleanupStatus::Cleaned => {
                agent_info!("wifi", "启动无线直连残留状态检查完成");
            }
            WifiCleanupStatus::PendingCleanup { reason } => {
                self.wifi_state
                    .lock()
                    .expect("wifi state lock poisoned")
                    .rearm_startup_recovery();
                agent_warn!(
                    "wifi",
                    "启动无线直连残留状态保留待清理（未完成） reason={reason}"
                );
            }
            WifiCleanupStatus::Failed { reason } => {
                self.wifi_state
                    .lock()
                    .expect("wifi state lock poisoned")
                    .rearm_startup_recovery();
                agent_warn!("wifi", "启动无线直连残留状态恢复失败 reason={reason}");
            }
        }
        status
    }

    /// Starts the independent process-level Wi-Fi uplink monitor task (if Wi-Fi Direct is
    /// supported on this manager).
    pub fn spawn_wifi_uplink_monitor(
        &self,
        check_interval: std::time::Duration,
    ) -> Option<crate::wifi::monitor::WifiUplinkMonitor> {
        if !self.wifi_supported {
            return None;
        }
        Some(crate::wifi::monitor::WifiUplinkMonitor::spawn(
            self.wifi_pool.clone(),
            check_interval,
        ))
    }

    /// Disconnects all managed secondary Wi-Fi adapters and restores original OS route/DNS
    /// settings (called on graceful shutdown, setup exit, or remote uninstall).
    pub async fn shutdown_wifi(&self) -> WifiCleanupStatus {
        if !self.wifi_supported {
            return WifiCleanupStatus::Cleaned;
        }
        let _ = self.wifi_pool.assess_host().await;
        let status = self.wifi_pool.disconnect_all_and_restore_status().await;
        match &status {
            WifiCleanupStatus::Cleaned => {}
            WifiCleanupStatus::PendingCleanup { reason } => {
                agent_warn!(
                    "wifi",
                    "停机清理未完成，副无线网卡记录保留待清理 reason={reason}"
                );
            }
            WifiCleanupStatus::Failed { reason } => {
                agent_warn!("wifi", "停机断开并还原无线直连网卡失败 reason={reason}");
            }
        }
        status
    }

    /// Re-evaluates Wi-Fi Direct identities against the newly loaded catalog.
    pub fn clear_wifi_identity_cache(&self) {
        let catalog = self.catalog.current_for_discovery();
        self.wifi_state
            .lock()
            .expect("wifi state lock poisoned")
            .refresh_for_catalog(&catalog);
    }

    /// Lists all tracked Wi-Fi Direct printers without triggering a new scan.
    pub async fn list_wifi_devices(&self) -> Vec<ReportedDevice> {
        wifi_ops::list_wifi_devices(self).await
    }

    /// Lists currently tracked Wi-Fi Direct printers from the authoritative permit snapshot
    /// without invoking `inspect_host()` or blocking on OS I/O.
    pub fn list_wifi_devices_from_permit(&self) -> Vec<ReportedDevice> {
        if !self.wifi_supported {
            return Vec::new();
        }
        if self.is_selection_enforced() && !self.should_run_bg_wifi_scan() {
            return Vec::new();
        }
        let now = tokio::time::Instant::now();
        let snap = self.wifi_pool.permit_snapshot();
        let eligible: Vec<String> = if snap.is_active_at(now) {
            snap.eligible_nic_ids.iter().cloned().collect()
        } else {
            Vec::new()
        };
        let scan_restricted = snap
            .assessment
            .as_ref()
            .is_some_and(|a| a.scan_restricted_by_location);
        let catalog = self.catalog.current();
        let mut state = self.wifi_state.lock().expect("wifi state lock poisoned");
        state.hydrate_from_secrets(&self.wifi_pool, &catalog);
        state.build_reported_devices(&self.wifi_pool, &eligible, scan_restricted)
    }

    /// Builds a `ReportedDevice` snapshot for one tracked Wi-Fi Direct device from cached host
    /// assessment and live connection pool state without blocking on OS I/O.
    pub(crate) fn reported_wifi_device_cached(&self, device_key: &str) -> Option<ReportedDevice> {
        if !self.has_wifi_direct()
            || !self.is_device_selected(lp_agent_proto::TransportKind::WifiDirect, device_key)
        {
            return None;
        }
        let state = self.wifi_state.lock().expect("wifi state lock poisoned");
        let (eligible, scan_restricted) = state
            .last_assessment()
            .map(|a| (a.eligible_nic_ids, a.scan_restricted_by_location))
            .unwrap_or_default();
        state
            .build_reported_devices(&self.wifi_pool, &eligible, scan_restricted)
            .into_iter()
            .find(|d| d.device_key == device_key)
    }

    /// Returns `true` when `device_key` has scan-discovered candidate BSSIDs or a name-only
    /// (`bssid == None`) scan observation awaiting live verification in this run.
    pub(crate) fn has_pending_bssid_candidates(&self, device_key: &str) -> bool {
        self.wifi_state
            .lock()
            .expect("wifi state lock poisoned")
            .has_pending_live_verification(device_key)
    }

    /// Executes an on-demand or periodic Wi-Fi Direct scan (`wifi.scan`).
    pub async fn wifi_scan(&self, req: &WifiScanRequest) -> WifiScanResult {
        wifi_ops::scan_wifi_direct(self, req).await
    }

    /// Saves and optionally live-verifies a Wi-Fi Direct passphrase (`wifi.set_credential`).
    pub async fn wifi_set_credential(
        &self,
        req: &WifiSetCredentialRequest,
    ) -> WifiSetCredentialResult {
        wifi_ops::set_wifi_credential(self, req).await
    }

    /// Clears a saved Wi-Fi Direct passphrase and disconnects (`wifi.clear_credential`).
    pub async fn wifi_clear_credential(
        &self,
        req: &WifiClearCredentialRequest,
    ) -> WifiClearCredentialResult {
        wifi_ops::clear_wifi_credential(self, req).await
    }

    /// Releases idle sticky Wi-Fi Direct connection(s) (`wifi.disconnect`).
    pub async fn wifi_disconnect(&self, req: &WifiDisconnectRequest) -> WifiDisconnectResult {
        wifi_ops::disconnect_wifi(self, req).await
    }
}
