//! Deterministic in-memory mock [`WifiDirectBackend`] for automated unit and integration tests.
//!
//! Supports:
//! - Multi-NIC topologies: 0 NICs, single primary Wi-Fi uplink (must stay untouched), wired primary
//!   uplink + N secondary Wi-Fi NICs, wireless primary uplink + N secondary Wi-Fi NICs, user-busy
//!   secondary Wi-Fi, and virtual adapters.
//! - Fault injection: OS location permission denial on scan (while direct connect by known SSID
//!   still succeeds), authentication failure, timeout, DHCP failure, mid-connection link drop, and
//!   leftover crash state recovery.
//! - Zero-pollution tracking: verifies route/DNS isolation is restored on disconnect/failure/crash
//!   recovery, primary uplink NICs are never touched, and zero permanent OS profiles are persisted.
//! - Loopback mock printer endpoint overrides (`127.0.0.1:<port>`) for end-to-end protocol tests.

#[path = "mock_fixtures.rs"]
mod fixtures;

use fixtures::mock_bssid_eq;
pub use fixtures::{MockWifiAp, MockWifiEvent, MockWifiNic};

use crate::wifi::{
    Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiConnectRequest, WifiDirectBackend,
    WifiDisconnectOutcome, WifiError, WifiFuture, WifiHostSnapshot, WifiInterfaceStatus, WifiLease,
    WifiLinkState, WifiResult,
    permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit},
    pool::PoolWriteCap,
};
use lp_agent_proto::ScannedWifiAp;
use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

struct MockWifiState {
    supported: bool,
    primary_uplink_override: Option<PrimaryUplinkKind>,
    nics: BTreeMap<String, MockWifiNic>,
    aps: Vec<MockWifiAp>,
    list_error: Option<WifiError>,
    scan_error: Option<WifiError>,
    inspect_gate: Option<(Arc<Notify>, Arc<Notify>)>,
    scan_gate: Option<(Arc<Notify>, Arc<Notify>)>,
    connect_gate: Option<(Arc<Notify>, Arc<Notify>)>,
    disconnect_gate: Option<(Arc<Notify>, Arc<Notify>)>,
    events: Vec<MockWifiEvent>,
}

impl MockWifiState {
    fn effective_primary_uplink(&self) -> PrimaryUplinkKind {
        if let Some(kind) = self.primary_uplink_override {
            return kind;
        }
        if self.nics.values().any(|n| n.is_primary_uplink) {
            PrimaryUplinkKind::Wireless
        } else {
            PrimaryUplinkKind::Wired
        }
    }
}

/// Thread-safe mock Wi-Fi Direct backend injectable into [`crate::wifi::pool::WifiConnectionPool`].
#[derive(Clone)]
pub struct MockWifiDirectBackend {
    state: Arc<Mutex<MockWifiState>>,
}

impl Default for MockWifiDirectBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MockWifiDirectBackend {
    /// Creates an empty supported mock backend with zero NICs and zero APs.
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(MockWifiState {
                supported: true,
                primary_uplink_override: None,
                nics: BTreeMap::new(),
                aps: Vec::new(),
                list_error: None,
                scan_error: None,
                inspect_gate: None,
                scan_gate: None,
                connect_gate: None,
                disconnect_gate: None,
                events: Vec::new(),
            })),
        }
    }

    /// Topology: wired Ethernet primary uplink (`eth0`, `203.0.113.10/24`) plus `secondary_count`
    /// unconnected secondary Wi-Fi adapters (`wlan0..`).
    pub fn with_wired_uplink_and_secondary(secondary_count: usize) -> (Self, UplinkHint) {
        let backend = Self::new();
        for idx in 0..secondary_count {
            backend.add_nic(MockWifiNic::secondary(idx as u8));
        }
        let uplink_ip = Ipv4Addr::new(203, 0, 113, 10);
        let hint = UplinkHint {
            platform_local_ip: Some(uplink_ip),
            platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
            protected_nic_ids: vec!["eth0".into()],
            protected_if_indices: vec![1],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(uplink_ip, 24)],
            uplink_ipv4_addrs: vec![uplink_ip],
            ..UplinkHint::default()
        };
        (backend, hint)
    }

    /// Topology: wireless primary uplink (`wlan0`, `203.0.113.10/24`) plus `secondary_count`
    /// unconnected secondary Wi-Fi adapters (`wlan1..`).
    pub fn with_wifi_uplink_and_secondary(secondary_count: usize) -> (Self, UplinkHint) {
        let backend = Self::new();
        backend.set_primary_uplink(PrimaryUplinkKind::Wireless);
        let uplink_ip = Ipv4Addr::new(203, 0, 113, 10);
        let primary = MockWifiNic::primary_wifi_uplink(0, "OfficeMainWiFi", uplink_ip);
        let primary_if_index = primary.if_index;
        backend.add_nic(primary);
        for idx in 1..=secondary_count {
            backend.add_nic(MockWifiNic::secondary(idx as u8));
        }
        let hint = UplinkHint {
            platform_local_ip: Some(uplink_ip),
            platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
            protected_nic_ids: vec!["wlan0".into()],
            protected_if_indices: vec![primary_if_index],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(uplink_ip, 24)],
            uplink_ipv4_addrs: vec![uplink_ip],
            ..UplinkHint::default()
        };
        (backend, hint)
    }

    /// Topology: single Wi-Fi adapter that is itself the primary uplink (pure WLAN).
    pub fn with_single_wifi_uplink_only() -> (Self, UplinkHint) {
        Self::with_wifi_uplink_and_secondary(0)
    }

    /// Topology: unknown primary uplink medium (fail closed) with `secondary_count` Wi-Fi adapters.
    pub fn with_unknown_uplink_and_secondary(secondary_count: usize) -> (Self, UplinkHint) {
        let backend = Self::new();
        backend.set_primary_uplink(PrimaryUplinkKind::Unknown);
        for idx in 0..secondary_count {
            backend.add_nic(MockWifiNic::secondary(idx as u8));
        }
        (backend, UplinkHint::default())
    }

    pub fn set_supported(&self, supported: bool) {
        self.state.lock().unwrap().supported = supported;
    }

    pub fn set_primary_uplink(&self, kind: PrimaryUplinkKind) {
        self.state.lock().unwrap().primary_uplink_override = Some(kind);
    }

    pub fn add_nic(&self, nic: MockWifiNic) {
        self.state
            .lock()
            .unwrap()
            .nics
            .insert(nic.nic_id.clone(), nic);
    }

    pub fn remove_nic(&self, nic_id: &str) {
        self.state.lock().unwrap().nics.remove(nic_id);
    }

    pub fn with_nic<F, R>(&self, nic_id: &str, f: F) -> Option<R>
    where
        F: FnOnce(&mut MockWifiNic) -> R,
    {
        self.state.lock().unwrap().nics.get_mut(nic_id).map(f)
    }

    pub fn add_ap(&self, ap: MockWifiAp) {
        let mut guard = self.state.lock().unwrap();
        if let Some(existing) = guard
            .aps
            .iter_mut()
            .find(|a| a.ssid == ap.ssid && mock_bssid_eq(a.bssid.as_deref(), ap.bssid.as_deref()))
        {
            *existing = ap;
        } else {
            guard.aps.push(ap);
        }
    }

    pub fn remove_ap(&self, ssid: &str) {
        self.state.lock().unwrap().aps.retain(|a| a.ssid != ssid);
    }

    pub fn remove_ap_by_bssid(&self, ssid: &str, bssid: Option<&str>) {
        self.state
            .lock()
            .unwrap()
            .aps
            .retain(|a| !(a.ssid == ssid && mock_bssid_eq(a.bssid.as_deref(), bssid)));
    }

    pub fn with_ap<F, R>(&self, ssid: &str, f: F) -> Option<R>
    where
        F: FnOnce(&mut MockWifiAp) -> R,
    {
        self.state
            .lock()
            .unwrap()
            .aps
            .iter_mut()
            .find(|a| a.ssid == ssid)
            .map(f)
    }

    pub fn set_list_error(&self, err: Option<WifiError>) {
        self.state.lock().unwrap().list_error = err;
    }

    pub fn set_scan_error(&self, err: Option<WifiError>) {
        self.state.lock().unwrap().scan_error = err;
    }

    /// Installs an optional `(started, release)` synchronization gate on `inspect_host()`.
    pub fn set_inspect_gate(&self, gate: Option<(Arc<Notify>, Arc<Notify>)>) {
        self.state.lock().unwrap().inspect_gate = gate;
    }

    /// Installs an optional `(started, release)` synchronization gate on `scan()` so async tests
    /// can hold a scan in flight to verify non-blocking session responsiveness and cancellation.
    pub fn set_scan_gate(&self, gate: Option<(Arc<Notify>, Arc<Notify>)>) {
        self.state.lock().unwrap().scan_gate = gate;
    }

    /// Installs an optional `(started, release)` synchronization gate on `connect()`.
    pub fn set_connect_gate(&self, gate: Option<(Arc<Notify>, Arc<Notify>)>) {
        self.state.lock().unwrap().connect_gate = gate;
    }

    /// Installs an optional `(started, release)` synchronization gate on `disconnect()`.
    pub fn set_disconnect_gate(&self, gate: Option<(Arc<Notify>, Arc<Notify>)>) {
        self.state.lock().unwrap().disconnect_gate = gate;
    }

    /// Toggles whether `nic_id` is currently protected as a primary uplink adapter.
    pub fn set_nic_primary_uplink(&self, nic_id: &str, primary: bool) {
        if let Some(nic) = self.state.lock().unwrap().nics.get_mut(nic_id) {
            nic.is_primary_uplink = primary;
        }
    }

    /// Marks `nic_id` as having leftover route/DNS isolation from a simulated prior crash.
    pub fn set_leftover_dirty_state(&self, nic_id: &str, dirty: bool) {
        if let Some(nic) = self.state.lock().unwrap().nics.get_mut(nic_id) {
            nic.leftover_dirty_state = dirty;
            if dirty {
                nic.route_isolated = true;
                nic.dns_isolated = true;
            }
        }
    }

    /// Simulates the user (or OS auto-connect) switching `nic_id` onto a different non-agent
    /// Wi-Fi network while the agent still remembers an older SoftAP association on that NIC.
    pub fn simulate_user_switch_network(&self, nic_id: &str, user_ssid: &str, user_ip: Ipv4Addr) {
        if let Some(nic) = self.state.lock().unwrap().nics.get_mut(nic_id) {
            nic.link_state = WifiLinkState::Connected;
            nic.current_ssid = Some(user_ssid.to_owned());
            nic.ipv4_addrs = vec![Ipv4Cidr::new(user_ip, 24)];
            nic.active_lease = None;
            nic.connection_owned_by_agent = false;
            nic.active_connection_token = Some(format!("user-conn-{user_ssid}"));
            nic.route_isolated = false;
            nic.dns_isolated = false;
        }
    }

    /// Simulates a sudden mid-connection link drop (for example printer powered off or moved out of
    /// range) on `nic_id` without going through `disconnect()`.
    pub fn simulate_disconnect(&self, nic_id: &str) {
        let mut guard = self.state.lock().unwrap();
        if let Some(nic) = guard.nics.get_mut(nic_id) {
            nic.link_state = WifiLinkState::Disconnected;
            nic.current_ssid = None;
            nic.ipv4_addrs.clear();
            nic.active_lease = None;
            nic.connection_owned_by_agent = false;
            nic.active_connection_token = None;
        }
        guard.events.push(MockWifiEvent::SimulatedDisconnect {
            nic_id: nic_id.to_owned(),
        });
    }

    pub fn events(&self) -> Vec<MockWifiEvent> {
        self.state.lock().unwrap().events.clone()
    }

    pub fn clear_events(&self) {
        self.state.lock().unwrap().events.clear();
    }

    pub fn inspect_count(&self) -> usize {
        self.state
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|e| matches!(e, MockWifiEvent::ListInterfaces))
            .count()
    }

    pub fn scan_count(&self) -> usize {
        self.state
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|e| matches!(e, MockWifiEvent::Scan { .. }))
            .count()
    }

    pub fn connect_attempts_for_ssid(&self, ssid: &str) -> usize {
        self.state
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|e| matches!(e, MockWifiEvent::ConnectAttempt { ssid: s, .. } if s == ssid))
            .count()
    }

    pub fn disconnect_count_for_nic(&self, nic_id: &str) -> usize {
        self.state
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|e| matches!(e, MockWifiEvent::Disconnect { nic_id: n } if n == nic_id))
            .count()
    }

    pub fn nic_snapshot(&self, nic_id: &str) -> Option<MockWifiNic> {
        self.state.lock().unwrap().nics.get(nic_id).cloned()
    }

    /// Returns `true` when every NIC has clean OS route/DNS state and zero persisted profiles.
    pub fn all_nics_clean(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .nics
            .values()
            .all(MockWifiNic::is_clean)
    }
}

impl WifiDirectBackend for MockWifiDirectBackend {
    fn is_supported(&self) -> bool {
        self.state.lock().unwrap().supported
    }

    fn inspect_host<'a>(
        &'a self,
        _uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
        Box::pin(async move {
            let gate = {
                let mut guard = self.state.lock().unwrap();
                guard.events.push(MockWifiEvent::ListInterfaces);
                guard.inspect_gate.clone()
            };
            if let Some((started, release)) = gate {
                started.notify_waiters();
                release.notified().await;
            }
            let guard = self.state.lock().unwrap();
            if !guard.supported {
                return Err(WifiError::NotSupported);
            }
            if let Some(ref err) = guard.list_error {
                return Err(err.clone());
            }
            let primary_uplink = guard.effective_primary_uplink();
            let interfaces = guard
                .nics
                .values()
                .map(MockWifiNic::to_interface_info)
                .collect();
            Ok(WifiHostSnapshot {
                primary_uplink,
                interfaces,
            })
        })
    }

    fn scan<'a>(
        &'a self,
        nic_id: &'a str,
        _timeout: Duration,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<Vec<ScannedWifiAp>>> {
        let nic_id = nic_id.to_owned();
        Box::pin(async move {
            permit.check()?;
            let gate = {
                let mut guard = self.state.lock().unwrap();
                guard.events.push(MockWifiEvent::Scan {
                    nic_id: nic_id.clone(),
                });
                if !guard.supported {
                    return Err(WifiError::NotSupported);
                }
                match guard.effective_primary_uplink() {
                    PrimaryUplinkKind::Wired => {}
                    PrimaryUplinkKind::Wireless => {
                        return Err(WifiError::WirelessUplinkDisabled);
                    }
                    PrimaryUplinkKind::Unknown => {
                        return Err(WifiError::UplinkUnknown);
                    }
                }
                {
                    let nic = guard
                        .nics
                        .get_mut(&nic_id)
                        .ok_or_else(|| WifiError::NicNotFound(nic_id.clone()))?;
                    nic.touched_by_agent = true;
                    if nic.is_primary_uplink {
                        return Err(WifiError::PermissionDenied(
                            "禁止在主上行网卡上执行直连扫描".into(),
                        ));
                    }
                }
                guard.scan_gate.clone()
            };
            if let Some((started, release)) = gate {
                started.notify_waiters();
                release.notified().await;
            }
            permit.check()?;
            let guard = self.state.lock().unwrap();
            if let Some(ref err) = guard.scan_error {
                return Err(err.clone());
            }
            Ok(guard
                .aps
                .iter()
                .filter(|ap| ap.visible_in_scan)
                .map(MockWifiAp::to_scanned_ap)
                .collect())
        })
    }

    fn connect<'a>(
        &'a self,
        req: WifiConnectRequest<'a>,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiLease>> {
        let nic_id = req.nic_id.to_owned();
        let ssid = req.ssid.to_owned();
        let requested_bssid = req.bssid.map(str::to_owned);
        let supplied_pw = req.passphrase.map(|p| p.as_str().to_owned());
        let has_passphrase = supplied_pw.is_some();

        Box::pin(async move {
            permit.check()?;
            let (delay, gate) = {
                let mut guard = self.state.lock().unwrap();
                guard.events.push(MockWifiEvent::ConnectAttempt {
                    nic_id: nic_id.clone(),
                    ssid: ssid.clone(),
                    has_passphrase,
                });
                if !guard.supported {
                    return Err(WifiError::NotSupported);
                }
                match guard.effective_primary_uplink() {
                    PrimaryUplinkKind::Wired => {}
                    PrimaryUplinkKind::Wireless => {
                        return Err(WifiError::WirelessUplinkDisabled);
                    }
                    PrimaryUplinkKind::Unknown => {
                        return Err(WifiError::UplinkUnknown);
                    }
                }
                {
                    let nic = guard
                        .nics
                        .get_mut(&nic_id)
                        .ok_or_else(|| WifiError::NicNotFound(nic_id.clone()))?;
                    nic.touched_by_agent = true;
                    if nic.is_primary_uplink {
                        return Err(WifiError::PermissionDenied("禁止接管主上行网卡".into()));
                    }
                    nic.route_isolated = true;
                    nic.dns_isolated = true;
                    nic.link_state = WifiLinkState::Connecting;
                }
                let delay = guard
                    .aps
                    .iter()
                    .find(|ap| {
                        ap.ssid == ssid
                            && requested_bssid
                                .as_deref()
                                .is_none_or(|want| mock_bssid_eq(ap.bssid.as_deref(), Some(want)))
                    })
                    .map(|ap| ap.connect_delay)
                    .unwrap_or(Duration::ZERO);
                (delay, guard.connect_gate.clone())
            };

            if let Some((started, release)) = gate {
                started.notify_waiters();
                release.notified().await;
            }
            permit.check()?;
            if !delay.is_zero() {
                permit.sleep_guarded(delay).await?;
            }
            permit.check()?;

            let mut guard = self.state.lock().unwrap();
            let outcome: WifiResult<WifiLease> = (|| {
                let ap = guard
                    .aps
                    .iter_mut()
                    .find(|ap| {
                        ap.ssid == ssid
                            && requested_bssid
                                .as_deref()
                                .is_none_or(|want| mock_bssid_eq(ap.bssid.as_deref(), Some(want)))
                    })
                    .ok_or_else(|| WifiError::SsidNotFound(ssid.clone()))?;
                if let Some(ref err) = ap.connect_error {
                    return Err(err.clone());
                }
                if ap.connect_failures_remaining > 0 {
                    ap.connect_failures_remaining -= 1;
                    return Err(ap
                        .transient_connect_error
                        .clone()
                        .unwrap_or_else(|| WifiError::Timeout("关联超时".into())));
                }
                match (&ap.expected_passphrase, &supplied_pw) {
                    (None, _) => {}
                    (Some(expected), Some(actual)) if actual == expected => {}
                    (Some(_), _) => {
                        return Err(WifiError::AuthFailed("4-way handshake failed".into()));
                    }
                }

                let lease_ssid = ap.ssid.clone();
                let lease_bssid = ap.bssid.clone();
                let local_ip = ap.assigned_local_ip;
                let prefix_len = ap.prefix_len;
                let dhcp_server_ip = ap.dhcp_server_ip;
                let gateway_ip = ap.gateway_ip;
                let mock_endpoints = ap.mock_endpoints.clone();

                let nic = guard
                    .nics
                    .get_mut(&nic_id)
                    .ok_or_else(|| WifiError::NicNotFound(nic_id.clone()))?;
                let lease = WifiLease {
                    nic_id: nic.nic_id.clone(),
                    interface_name: Some(nic.nic_id.clone()),
                    if_index: Some(nic.if_index),
                    ssid: lease_ssid.clone(),
                    bssid: lease_bssid,
                    local_ip,
                    prefix_len,
                    dhcp_server_ip,
                    gateway_ip,
                    mock_endpoints,
                };
                nic.link_state = WifiLinkState::Connected;
                nic.current_ssid = Some(lease_ssid.clone());
                nic.ipv4_addrs = vec![Ipv4Cidr::new(local_ip, prefix_len)];
                nic.active_lease = Some(lease.clone());
                nic.connection_owned_by_agent = true;
                nic.active_connection_token =
                    Some(format!("lp-agent-wd-mock-{}-{}", nic.nic_id, lease_ssid));
                Ok(lease)
            })();

            match outcome {
                Ok(lease) => {
                    guard
                        .events
                        .push(MockWifiEvent::ConnectSucceeded { nic_id, ssid });
                    Ok(lease)
                }
                Err(err) => {
                    if let Some(nic) = guard.nics.get_mut(&nic_id) {
                        nic.link_state = WifiLinkState::Disconnected;
                        nic.current_ssid = None;
                        nic.ipv4_addrs.clear();
                        nic.active_lease = None;
                        nic.connection_owned_by_agent = false;
                        nic.active_connection_token = None;
                        nic.route_isolated = false;
                        nic.dns_isolated = false;
                    }
                    guard.events.push(MockWifiEvent::ConnectFailed {
                        nic_id,
                        ssid,
                        error: err.clone(),
                    });
                    Err(err)
                }
            }
        })
    }

    fn disconnect<'a>(
        &'a self,
        nic_id: &'a str,
        permit: &'a WifiCleanupPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>> {
        let nic_id = nic_id.to_owned();
        let expected_ssid = permit.record().ssid().to_owned();
        Box::pin(async move {
            permit.check()?;
            let gate = {
                let guard = self.state.lock().unwrap();
                if !guard.supported {
                    return Err(WifiError::NotSupported);
                }
                let nic = guard
                    .nics
                    .get(&nic_id)
                    .ok_or_else(|| WifiError::NicNotFound(nic_id.clone()))?;
                if nic.is_primary_uplink {
                    return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
                }
                guard.disconnect_gate.clone()
            };
            if let Some((started, release)) = gate {
                started.notify_waiters();
                release.notified().await;
            }
            permit.check()?;
            let mut guard = self.state.lock().unwrap();
            let (is_primary, is_superseded, current_ssid) = {
                let nic = guard
                    .nics
                    .get(&nic_id)
                    .ok_or_else(|| WifiError::NicNotFound(nic_id.clone()))?;
                let superseded = nic.link_state == WifiLinkState::Connected
                    && (!nic.is_live_agent_association()
                        || (!expected_ssid.is_empty()
                            && nic.current_ssid.as_deref() != Some(expected_ssid.as_str())));
                (nic.is_primary_uplink, superseded, nic.current_ssid.clone())
            };
            if is_primary {
                return Err(WifiError::PermissionDenied("禁止断开主上行网卡".into()));
            }
            if is_superseded {
                if let Some(nic) = guard.nics.get_mut(&nic_id) {
                    nic.leftover_dirty_state = false;
                    nic.active_lease = None;
                    nic.connection_owned_by_agent = false;
                    nic.active_connection_token = None;
                }
                guard
                    .events
                    .push(MockWifiEvent::DisconnectSkippedSuperseded {
                        nic_id,
                        current_ssid,
                    });
                return Ok(WifiDisconnectOutcome::SupersededByOtherConnection);
            }
            guard.events.push(MockWifiEvent::Disconnect {
                nic_id: nic_id.clone(),
            });
            let nic = guard
                .nics
                .get_mut(&nic_id)
                .ok_or_else(|| WifiError::NicNotFound(nic_id.clone()))?;
            nic.touched_by_agent = true;
            nic.link_state = WifiLinkState::Disconnected;
            nic.current_ssid = None;
            nic.ipv4_addrs.clear();
            nic.active_lease = None;
            nic.connection_owned_by_agent = false;
            nic.active_connection_token = None;
            nic.route_isolated = false;
            nic.dns_isolated = false;
            nic.leftover_dirty_state = false;
            Ok(WifiDisconnectOutcome::Cleaned)
        })
    }

    fn query_status<'a>(
        &'a self,
        nic_id: &'a str,
    ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>> {
        let nic_id = nic_id.to_owned();
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            guard.events.push(MockWifiEvent::QueryStatus {
                nic_id: nic_id.clone(),
            });
            if !guard.supported {
                return Err(WifiError::NotSupported);
            }
            let nic = guard
                .nics
                .get(&nic_id)
                .ok_or_else(|| WifiError::NicNotFound(nic_id.clone()))?;
            let lease = if nic.is_live_agent_association() {
                nic.active_lease.clone()
            } else {
                None
            };
            Ok(WifiInterfaceStatus {
                nic_id: nic.nic_id.clone(),
                state: nic.link_state,
                lease,
            })
        })
    }

    fn recover_leftover_state<'a>(
        &'a self,
        permit: &'a WifiRecoveryPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async move {
            permit.check()?;
            let mut guard = self.state.lock().unwrap();
            guard.events.push(MockWifiEvent::RecoverLeftoverState);
            match guard.effective_primary_uplink() {
                PrimaryUplinkKind::Wired => {}
                PrimaryUplinkKind::Wireless => return Err(WifiError::WirelessUplinkDisabled),
                PrimaryUplinkKind::Unknown => return Err(WifiError::UplinkUnknown),
            }
            let mut skipped_protected = false;
            let mut superseded_events = Vec::new();
            for nic in guard.nics.values_mut() {
                if !nic.leftover_dirty_state {
                    continue;
                }
                if permit.is_nic_in_use(&nic.nic_id) {
                    continue;
                }
                if nic.is_primary_uplink {
                    skipped_protected = true;
                    continue;
                }
                if nic.link_state == WifiLinkState::Connected && !nic.is_live_agent_association() {
                    nic.leftover_dirty_state = false;
                    nic.active_lease = None;
                    nic.connection_owned_by_agent = false;
                    nic.active_connection_token = None;
                    superseded_events.push((nic.nic_id.clone(), nic.current_ssid.clone()));
                    continue;
                }
                permit.check()?;
                nic.link_state = WifiLinkState::Disconnected;
                nic.current_ssid = None;
                nic.ipv4_addrs.clear();
                nic.active_lease = None;
                nic.connection_owned_by_agent = false;
                nic.active_connection_token = None;
                nic.route_isolated = false;
                nic.dns_isolated = false;
                nic.leftover_dirty_state = false;
            }
            for (nic_id, current_ssid) in superseded_events {
                guard
                    .events
                    .push(MockWifiEvent::DisconnectSkippedSuperseded {
                        nic_id,
                        current_ssid,
                    });
            }
            if skipped_protected {
                return Err(WifiError::PermissionDenied(
                    "存在受主上行保护的残留无线隔离记录，已跳过并保留重试标记".into(),
                ));
            }
            Ok(())
        })
    }
}
