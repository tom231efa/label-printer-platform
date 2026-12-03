//! Linux Wi-Fi Direct (SoftAP) backend using pure-Rust `zbus` over NetworkManager D-Bus.
//!
//! Safety & isolation invariants:
//! - Uses `AddAndActivateConnection2` with `persist="volatile"` and `bind-activation="dbus-client"`
//!   so temporary connections never hit disk, auto-delete on disconnect, and auto-deactivate if
//!   the agent exits unexpectedly.
//! - Isolates routing and DNS on the secondary adapter (`ipv4.never-default=true`,
//!   `ipv4.ignore-auto-dns=true`, `ipv4.ignore-auto-routes=true`, `ipv4.route-metric=20000`,
//!   `ipv6.method="disabled"`) and verifies positive DNS + route + kernel isolation proof after
//!   activation.
//! - Tracks exact activation ownership (`active_connection_path`, `settings_path`, `connection_id`,
//!   `connection_uuid`, `device_path`) so `disconnect` only tears down this agent's exact
//!   activation instance and never touches user or unrelated `lp-agent-wd-*` connections.

#[path = "linux_dbus.rs"]
mod dbus;
#[path = "linux_dbus_client.rs"]
mod dbus_client;
#[path = "linux_guard.rs"]
mod guard;
#[path = "linux_isolation.rs"]
mod isolation;
#[path = "linux_net.rs"]
mod net;
#[path = "linux_nm.rs"]
pub mod nm;
#[path = "linux_scan.rs"]
mod scan;
#[path = "linux_sysfs.rs"]
mod sysfs;

use crate::{
    agent_info, agent_warn,
    wifi::{
        UplinkHint, UplinkHintCache, WifiConnectRequest, WifiDirectBackend, WifiDisconnectOutcome,
        WifiError, WifiFuture, WifiHostSnapshot, WifiInterfaceStatus, WifiLease, WifiLinkState,
        WifiResult,
        linux::{
            dbus::{
                deactivate_and_cleanup_connection, delete_if_agent_volatile_profile,
                inspect_is_agent_volatile_profile, read_live_lease, wait_for_activation,
            },
            dbus_client::{NmDbusClient, SystemNmDbusClient},
            guard::{
                count_skipped_leftover_active_connections_excluding_in_use, guard_linux_connect,
                guard_linux_recover, plan_linux_disconnect,
                select_leftover_active_connections_excluding_in_use,
            },
            nm::{
                build_add_and_activate_options, build_connection_id,
                build_volatile_connection_settings, map_device_state,
            },
        },
        permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit},
        pool::PoolWriteCap,
    },
};
use lp_agent_proto::ScannedWifiAp;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    sync::Arc,
    time::Duration,
};
use zbus::OwnedObjectPath;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrackedNmConnection {
    pub(crate) active_connection_path: OwnedObjectPath,
    pub(crate) settings_path: OwnedObjectPath,
    pub(crate) connection_id: String,
    pub(crate) connection_uuid: String,
    pub(crate) device_path: OwnedObjectPath,
    pub(crate) ssid: String,
}

/// Linux native Wi-Fi Direct backend driven by NetworkManager over the system D-Bus.
pub struct LinuxWifiDirectBackend {
    pub(super) client: Arc<dyn NmDbusClient>,
    pub(super) tracked: std::sync::Mutex<HashMap<String, TrackedNmConnection>>,
    pub(super) uplink_hint_cache: UplinkHintCache,
}

impl Default for LinuxWifiDirectBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for LinuxWifiDirectBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tracked_count = self.tracked.lock().map(|g| g.len()).unwrap_or(0);
        f.debug_struct("LinuxWifiDirectBackend")
            .field("tracked_count", &tracked_count)
            .finish()
    }
}

impl LinuxWifiDirectBackend {
    /// Creates a new Linux NetworkManager backend without opening D-Bus until first use.
    pub fn new() -> Self {
        Self {
            client: Arc::new(SystemNmDbusClient::new()),
            tracked: std::sync::Mutex::new(HashMap::new()),
            uplink_hint_cache: UplinkHintCache::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_client(client: Arc<dyn NmDbusClient>) -> Self {
        Self {
            client,
            tracked: std::sync::Mutex::new(HashMap::new()),
            uplink_hint_cache: UplinkHintCache::default(),
        }
    }

    pub(super) fn effective_uplink_hint(
        &self,
        incoming: Option<&UplinkHint>,
    ) -> Option<UplinkHint> {
        self.uplink_hint_cache.effective_opt(incoming)
    }

    async fn connect_impl(
        &self,
        req: WifiConnectRequest<'_>,
        permit: &WifiPermitLease,
    ) -> WifiResult<WifiLease> {
        permit.check()?;
        let unique_uuid = uuid::Uuid::new_v4().to_string();
        let conn_id = build_connection_id(req.nic_id, &unique_uuid);
        let settings = build_volatile_connection_settings(
            req.nic_id,
            req.ssid,
            req.bssid,
            req.security,
            req.passphrase,
            &conn_id,
            &unique_uuid,
        )?;
        let options = build_add_and_activate_options();

        self.uplink_hint_cache.replace(req.uplink_hint);
        let (snapshot, primary_uplink, dev) = self
            .resolve_wifi_device_with_snapshot(req.nic_id, Some(req.uplink_hint))
            .await?;
        let dev = dev.ok_or_else(|| WifiError::NicNotFound(req.nic_id.to_owned()))?;
        guard_linux_connect(&snapshot, &dev, primary_uplink, Some(req.uplink_hint))?;
        let (_, powered) = map_device_state(dev.nm_state, dev.managed, dev.global_wifi_enabled);
        if !powered {
            return Err(WifiError::Io(
                "无线网卡当前不可用或未被 NetworkManager 管理".into(),
            ));
        }

        // Subscribe to Device.StateChanged BEFORE calling AddAndActivateConnection2 so fast
        // authentication failures or activations are never missed.
        let mut state_stream = self
            .client
            .subscribe_device_state_changed(dev.path.as_str(), req.ssid)
            .await?;

        permit.check()?;
        let (settings_path, active_conn_path) = self
            .client
            .add_and_activate_connection2(settings, dev.path.as_str(), options, req.ssid)
            .await?;

        // Record exact activation-instance ownership immediately so the pool's single per-NIC
        // cleanup owner tears down ONLY this activation if waiting fails or is cancelled.
        {
            let mut tracked = self.tracked.lock().expect("wifi tracked lock poisoned");
            tracked.insert(
                dev.interface.clone(),
                TrackedNmConnection {
                    active_connection_path: active_conn_path.clone(),
                    settings_path: settings_path.clone(),
                    connection_id: conn_id,
                    connection_uuid: unique_uuid,
                    device_path: dev.path.clone(),
                    ssid: req.ssid.to_owned(),
                },
            );
        }

        wait_for_activation(
            self.client.as_ref(),
            &dev,
            &active_conn_path,
            req.ssid,
            req.bssid,
            req.timeout,
            state_stream.as_mut(),
            permit,
        )
        .await
    }

    async fn disconnect_impl(
        &self,
        nic_id: &str,
        permit: &WifiCleanupPermit,
    ) -> WifiResult<WifiDisconnectOutcome> {
        permit.check()?;
        let effective_hint = self.effective_uplink_hint(None);
        let tracked_peek = self
            .tracked
            .lock()
            .expect("wifi tracked lock poisoned")
            .get(nic_id)
            .cloned();

        let (snapshot, _primary_uplink, dev) = self
            .resolve_wifi_device_with_snapshot(nic_id, effective_hint.as_ref())
            .await?;
        let plan = plan_linux_disconnect(
            &snapshot,
            nic_id,
            dev.as_ref(),
            tracked_peek.as_ref(),
            effective_hint.as_ref(),
        )?;

        let mut first_err: Option<WifiError> = None;
        for (ac_path, safe_settings) in &plan.deactivate {
            permit.check()?;
            if let Err(err) = deactivate_and_cleanup_connection(
                self.client.as_ref(),
                ac_path,
                safe_settings.as_ref(),
                permit,
            )
            .await
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        if plan.remove_tracked {
            self.tracked
                .lock()
                .expect("wifi tracked lock poisoned")
                .remove(nic_id);
        }
        if plan.outcome == WifiDisconnectOutcome::SupersededByOtherConnection {
            agent_info!(
                "wifi",
                "副网卡当前已被其他连接占用，跳过断开并标为已替换 nic={}",
                nic_id
            );
        }
        Ok(plan.outcome)
    }

    async fn query_status_impl(&self, nic_id: &str) -> WifiResult<WifiInterfaceStatus> {
        let effective_hint = self.effective_uplink_hint(None);
        let (snapshot, _, dev) = self
            .resolve_wifi_device_with_snapshot(nic_id, effective_hint.as_ref())
            .await?;
        let dev = dev.ok_or_else(|| WifiError::NicNotFound(nic_id.to_owned()))?;
        let (state, _powered) =
            map_device_state(dev.nm_state, dev.managed, dev.global_wifi_enabled);
        if state != WifiLinkState::Connected {
            self.tracked
                .lock()
                .expect("wifi tracked lock poisoned")
                .remove(&dev.interface);
            return Ok(WifiInterfaceStatus {
                nic_id: dev.interface,
                state,
                lease: None,
            });
        }
        let matched_tracked_ssid = {
            let mut guard = self.tracked.lock().expect("wifi tracked lock poisoned");
            match guard.get(&dev.interface) {
                Some(t)
                    if dev.active_connection.as_ref().is_some_and(|ac_path| {
                        snapshot
                            .active_details
                            .iter()
                            .find(|ac| ac.path == *ac_path)
                            .is_some_and(|ac| ac.matches_tracked(t))
                    }) =>
                {
                    Some(t.ssid.clone())
                }
                Some(_) => {
                    guard.remove(&dev.interface);
                    None
                }
                None => None,
            }
        };
        let lease = if let Some(ref tracked_ssid) = matched_tracked_ssid {
            read_live_lease(
                self.client.as_ref(),
                &dev,
                dev.active_connection.as_ref(),
                Some(tracked_ssid.as_str()),
                None,
            )
            .await
        } else {
            None
        };
        Ok(WifiInterfaceStatus {
            nic_id: dev.interface,
            state,
            lease,
        })
    }

    async fn recover_leftover_state_impl(&self, permit: &WifiRecoveryPermit) -> WifiResult<()> {
        permit.check()?;
        let effective_hint = self.effective_uplink_hint(None);
        let (snapshot, primary_uplink, _) = self
            .resolve_wifi_device_with_snapshot("", effective_hint.as_ref())
            .await?;
        // Fail-closed: NEVER deactivate connections or delete NM profiles during startup/setup
        // recovery unless primary-uplink protection evidence is present AND proven wired.
        guard_linux_recover(&snapshot, primary_uplink, effective_hint.as_ref())?;

        // Exclude any NICs currently in use by active/in-flight connections of this running agent
        // process so delayed leftover recovery never tears down live leases.
        let mut in_use_ac_paths: HashSet<String> = HashSet::new();
        let mut in_use_device_paths: HashSet<String> = HashSet::new();
        let mut in_use_settings_paths: HashSet<String> = HashSet::new();
        {
            let tracked = self.tracked.lock().expect("wifi tracked lock poisoned");
            for (nic, entry) in tracked.iter() {
                if permit.is_nic_in_use(nic) {
                    in_use_ac_paths.insert(entry.active_connection_path.as_str().to_owned());
                    in_use_settings_paths.insert(entry.settings_path.as_str().to_owned());
                    in_use_device_paths.insert(entry.device_path.as_str().to_owned());
                }
            }
        }
        for in_use_nic in permit.excluded_in_use_nics() {
            if let Ok(dev) = self
                .resolve_wifi_device(in_use_nic, effective_hint.as_ref())
                .await
            {
                in_use_device_paths.insert(dev.path.as_str().to_owned());
                if let Some(ac_path) = dev.active_connection {
                    in_use_ac_paths.insert(ac_path.as_str().to_owned());
                    if let Some(ac) = snapshot.active_details.iter().find(|a| a.path == ac_path)
                        && let Some(ref sp) = ac.connection_path
                    {
                        in_use_settings_paths.insert(sp.as_str().to_owned());
                    }
                }
            }
        }

        let empty_extra = HashSet::new();
        let initial_candidates = select_leftover_active_connections_excluding_in_use(
            &snapshot,
            &empty_extra,
            &in_use_ac_paths,
            &in_use_device_paths,
        );
        let extra_protected = if let Some(hint) = effective_hint.as_ref()
            && !initial_candidates.is_empty()
        {
            let candidate_devs: Vec<OwnedObjectPath> = initial_candidates
                .iter()
                .flat_map(|ac| ac.devices.iter().cloned())
                .collect();
            self.find_hint_protected_device_paths(&snapshot, &candidate_devs, hint)
                .await?
        } else {
            HashSet::new()
        };

        let mut skipped_protected = count_skipped_leftover_active_connections_excluding_in_use(
            &snapshot,
            &extra_protected,
            &in_use_ac_paths,
            &in_use_device_paths,
        ) > 0;
        if skipped_protected {
            agent_warn!(
                "wifi",
                "残留恢复跳过了受主上行保护的代理活动连接，将保留重试标记"
            );
        }

        // 1. Deactivate any non-default, non-protected, non-in-use leftover active connection ONLY
        //    after verifying its underlying NM profile is a genuinely unsaved/volatile agent
        //    profile (never deactivating a user's persistent disk-backed profile).
        let mut first_err: Option<WifiError> = None;
        for ac in select_leftover_active_connections_excluding_in_use(
            &snapshot,
            &extra_protected,
            &in_use_ac_paths,
            &in_use_device_paths,
        ) {
            permit.check()?;
            let Some(ref settings_path) = ac.connection_path else {
                continue;
            };
            match inspect_is_agent_volatile_profile(self.client.as_ref(), settings_path).await {
                Ok(true) => {}
                Ok(false) => continue,
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                    continue;
                }
            }
            let safe_settings = if snapshot
                .protected_settings_paths
                .contains(settings_path.as_str())
            {
                skipped_protected = true;
                None
            } else if in_use_settings_paths.contains(settings_path.as_str()) {
                None
            } else {
                Some(settings_path)
            };
            if let Err(err) = deactivate_and_cleanup_connection(
                self.client.as_ref(),
                &ac.path,
                safe_settings,
                permit,
            )
            .await
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        }

        // 2. Delete any lingering unsaved/volatile in-memory `lp-agent-wd-` settings profile.
        permit.check()?;
        let conn_paths = self.client.list_settings_connections().await?;
        for settings_path in conn_paths {
            if in_use_settings_paths.contains(settings_path.as_str()) {
                continue;
            }
            if snapshot
                .protected_settings_paths
                .contains(settings_path.as_str())
            {
                match inspect_is_agent_volatile_profile(self.client.as_ref(), &settings_path).await
                {
                    Ok(true) => {
                        skipped_protected = true;
                        agent_warn!(
                            "wifi",
                            "残留恢复跳过受主上行保护的代理临时配置 path={}",
                            settings_path.as_str()
                        );
                    }
                    Ok(false) => {}
                    Err(err) if first_err.is_none() => first_err = Some(err),
                    Err(_) => {}
                }
                continue;
            }
            permit.check()?;
            if let Err(err) =
                delete_if_agent_volatile_profile(self.client.as_ref(), &settings_path, permit).await
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        }

        if let Some(err) = first_err {
            return Err(err);
        }
        if skipped_protected {
            return Err(WifiError::PermissionDenied(
                "残留恢复跳过了受主上行保护的代理连接或配置，需待安全后重试".into(),
            ));
        }
        self.tracked
            .lock()
            .expect("wifi tracked lock poisoned")
            .retain(|nic, _| permit.is_nic_in_use(nic));
        Ok(())
    }
}

impl WifiDirectBackend for LinuxWifiDirectBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn inspect_host<'a>(
        &'a self,
        uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
        Box::pin(async move { self.inspect_host_impl(uplink_hint).await })
    }

    fn scan<'a>(
        &'a self,
        nic_id: &'a str,
        timeout: Duration,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<Vec<ScannedWifiAp>>> {
        let nic = nic_id.to_owned();
        Box::pin(async move { self.scan_impl(&nic, timeout, permit).await })
    }

    fn connect<'a>(
        &'a self,
        req: WifiConnectRequest<'a>,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiLease>> {
        Box::pin(async move { self.connect_impl(req, permit).await })
    }

    fn disconnect<'a>(
        &'a self,
        nic_id: &'a str,
        permit: &'a WifiCleanupPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>> {
        let nic = nic_id.to_owned();
        Box::pin(async move { self.disconnect_impl(&nic, permit).await })
    }

    fn query_status<'a>(
        &'a self,
        nic_id: &'a str,
    ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>> {
        let nic = nic_id.to_owned();
        Box::pin(async move { self.query_status_impl(&nic).await })
    }

    fn recover_leftover_state<'a>(
        &'a self,
        permit: &'a WifiRecoveryPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async move { self.recover_leftover_state_impl(permit).await })
    }
}

#[cfg(test)]
pub(super) fn test_owned_variant(v: zbus::Variant<'static>) -> zbus::OwnedVariant {
    zbus::OwnedVariant::try_from(v).unwrap()
}

#[cfg(test)]
pub(crate) mod test_helpers {
    pub(crate) use super::{
        TrackedNmConnection,
        dbus::ResolvedWifiDevice,
        guard::{
            LinuxDeviceSummary, classify_linux_primary_uplink_with_routes,
            count_skipped_leftover_active_connections_excluding_in_use, plan_linux_disconnect,
            select_leftover_active_connections_excluding_in_use,
        },
        isolation::{LinuxActivationIsolationEvidence, verify_linux_isolation_evidence},
        net::{
            LinuxDefaultRoute, LinuxLiveRouteSnapshot, LinuxPeerRouteOutcome,
            LinuxSysfsNicEvidence, lookup_peer_route_with,
        },
        scan::{ActiveConnectionSnapshot, ManagerSnapshot},
    };
    use std::collections::HashSet;

    pub(crate) fn empty_manager_snapshot() -> ManagerSnapshot {
        ManagerSnapshot {
            devices: Vec::new(),
            primary_connection: None,
            active_details: Vec::new(),
            global_wifi_enabled: true,
            protected_device_paths: HashSet::new(),
            protected_settings_paths: HashSet::new(),
        }
    }
}

#[cfg(test)]
#[path = "linux_guard_tests.rs"]
mod guard_tests;

#[cfg(test)]
#[path = "linux_r4_tests.rs"]
mod r4_tests;

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
