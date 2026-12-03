//! Pure-logic Linux `WifiDirectBackend` fixture for the randomized NIC safety state machine.
//!
//! Wires `plan_linux_disconnect`, `select_leftover_active_connections_excluding_in_use`,
//! `count_skipped_leftover_active_connections_excluding_in_use`, and
//! `verify_linux_activation_isolated` directly into `WifiConnectionPool`.

use crate::wifi::{
    Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiConnectRequest, WifiDirectBackend,
    WifiDisconnectOutcome, WifiError, WifiFuture, WifiHostSnapshot, WifiInterfaceInfo,
    WifiInterfaceStatus, WifiLease, WifiLinkState, WifiNicRole, WifiResult,
    linux::test_helpers::{
        ActiveConnectionSnapshot, LinuxActivationIsolationEvidence, ManagerSnapshot,
        ResolvedWifiDevice, TrackedNmConnection,
        count_skipped_leftover_active_connections_excluding_in_use, empty_manager_snapshot,
        plan_linux_disconnect, select_leftover_active_connections_excluding_in_use,
        verify_linux_isolation_evidence,
    },
    permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit, WifiWritePermit},
    pool::PoolWriteCap,
};
use lp_agent_proto::ScannedWifiAp;
use std::{
    collections::{BTreeMap, HashSet},
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;
use zbus::OwnedObjectPath;

pub(super) const LINUX_NICS: [&str; 2] = ["wlan1", "wlan2"];

fn op(path: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).expect("valid synthetic D-Bus object path")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinuxUplinkMode {
    Wired,
    Wireless,
    Unknown,
    NmUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinuxIsoFault {
    None,
    Default4Leak,
    Default6Leak,
    DnsLeak,
}

#[derive(Debug, Clone)]
pub(super) enum LinuxNicLive {
    Disconnected,
    AgentConnected {
        ac_path: String,
        settings_path: String,
        conn_id: String,
        ssid: String,
        bssid: String,
        ip: Ipv4Addr,
        default4: bool,
        default6: bool,
        dns_servers: Vec<String>,
    },
    UserConnected {
        ac_path: String,
        ssid: String,
        ip: Ipv4Addr,
    },
}

pub(super) struct SimLinuxState {
    pub(super) uplink_mode: LinuxUplinkMode,
    pub(super) uplink_hint: Option<UplinkHint>,
    pub(super) nics: BTreeMap<String, LinuxNicLive>,
    pub(super) tracked: BTreeMap<String, TrackedNmConnection>,
    pub(super) nm_active_agent: BTreeMap<String, (String, String, String)>,
    next_conn_seq: u64,
    pub(super) next_fault: LinuxIsoFault,
    pub(super) connect_gate: Option<(Arc<Notify>, Arc<Notify>)>,
    pub(super) violations: Vec<String>,
    pub(super) total_writes: usize,
}

#[derive(Clone)]
pub(super) struct SimLinuxBackend {
    pub(super) state: Arc<Mutex<SimLinuxState>>,
    expected_peer_epoch: Arc<AtomicU64>,
}

impl SimLinuxBackend {
    pub(super) fn new(expected_peer_epoch: Arc<AtomicU64>) -> Self {
        let mut nics = BTreeMap::new();
        nics.insert("wlan1".to_owned(), LinuxNicLive::Disconnected);
        nics.insert("wlan2".to_owned(), LinuxNicLive::Disconnected);
        Self {
            state: Arc::new(Mutex::new(SimLinuxState {
                uplink_mode: LinuxUplinkMode::Wired,
                uplink_hint: None,
                nics,
                tracked: BTreeMap::new(),
                nm_active_agent: BTreeMap::new(),
                next_conn_seq: 1,
                next_fault: LinuxIsoFault::None,
                connect_gate: None,
                violations: Vec::new(),
                total_writes: 0,
            })),
            expected_peer_epoch,
        }
    }

    fn dev_path(nic_id: &str) -> String {
        format!("/org/freedesktop/NetworkManager/Devices/{nic_id}")
    }

    fn if_index(nic_id: &str) -> u32 {
        if nic_id == "wlan1" { 31 } else { 32 }
    }

    fn build_manager_snapshot(st: &SimLinuxState) -> ManagerSnapshot {
        let mut snap = empty_manager_snapshot();
        snap.devices.push(op(&Self::dev_path("wlan1")));
        snap.devices.push(op(&Self::dev_path("wlan2")));
        match st.uplink_mode {
            LinuxUplinkMode::Wired => {
                let eth_ac = op("/org/freedesktop/NetworkManager/ActiveConnection/eth0");
                let eth_dev = op("/org/freedesktop/NetworkManager/Devices/eth0");
                let eth_set = op("/org/freedesktop/NetworkManager/Settings/eth0");
                snap.devices.push(eth_dev.clone());
                snap.primary_connection = Some(eth_ac.clone());
                snap.protected_device_paths
                    .insert(eth_dev.as_str().to_owned());
                snap.protected_settings_paths
                    .insert(eth_set.as_str().to_owned());
                snap.active_details.push(ActiveConnectionSnapshot {
                    path: eth_ac,
                    id: Some("Wired Ethernet".into()),
                    uuid: Some("uuid-eth0".into()),
                    connection_path: Some(eth_set),
                    devices: vec![eth_dev],
                    default4: true,
                    default6: false,
                    is_primary: true,
                });
            }
            LinuxUplinkMode::Wireless => {
                let w_ac = op("/org/freedesktop/NetworkManager/ActiveConnection/wlan1_main");
                let w_dev = op(&Self::dev_path("wlan1"));
                let w_set = op("/org/freedesktop/NetworkManager/Settings/wlan1_main");
                snap.primary_connection = Some(w_ac.clone());
                snap.protected_device_paths
                    .insert(w_dev.as_str().to_owned());
                snap.protected_settings_paths
                    .insert(w_set.as_str().to_owned());
                snap.active_details.push(ActiveConnectionSnapshot {
                    path: w_ac,
                    id: Some("OfficeMainWiFi".into()),
                    uuid: Some("uuid-wlan1-main".into()),
                    connection_path: Some(w_set),
                    devices: vec![w_dev],
                    default4: true,
                    default6: false,
                    is_primary: true,
                });
            }
            LinuxUplinkMode::Unknown | LinuxUplinkMode::NmUnavailable => {}
        }

        for (nic_id, live) in &st.nics {
            match live {
                LinuxNicLive::AgentConnected {
                    ac_path,
                    settings_path,
                    conn_id,
                    default4,
                    default6,
                    ..
                } => {
                    snap.active_details.push(ActiveConnectionSnapshot {
                        path: op(ac_path),
                        id: Some(conn_id.clone()),
                        uuid: Some(format!("uuid-{conn_id}")),
                        connection_path: Some(op(settings_path)),
                        devices: vec![op(&Self::dev_path(nic_id))],
                        default4: *default4,
                        default6: *default6,
                        is_primary: false,
                    });
                }
                LinuxNicLive::UserConnected { ac_path, ssid, .. } => {
                    snap.active_details.push(ActiveConnectionSnapshot {
                        path: op(ac_path),
                        id: Some(format!("User-{ssid}")),
                        uuid: Some(format!("uuid-user-{ssid}")),
                        connection_path: Some(op("/org/freedesktop/NetworkManager/Settings/user")),
                        devices: vec![op(&Self::dev_path(nic_id))],
                        default4: false,
                        default6: false,
                        is_primary: false,
                    });
                }
                LinuxNicLive::Disconnected => {}
            }
        }
        snap
    }

    fn resolve_device(st: &SimLinuxState, nic_id: &str) -> ResolvedWifiDevice {
        let is_primary = st.uplink_mode == LinuxUplinkMode::Wireless && nic_id == "wlan1";
        let active_connection = if is_primary {
            Some(op(
                "/org/freedesktop/NetworkManager/ActiveConnection/wlan1_main",
            ))
        } else {
            match st.nics.get(nic_id) {
                Some(LinuxNicLive::AgentConnected { ac_path, .. })
                | Some(LinuxNicLive::UserConnected { ac_path, .. }) => Some(op(ac_path)),
                _ => None,
            }
        };
        ResolvedWifiDevice {
            path: op(&Self::dev_path(nic_id)),
            interface: nic_id.to_owned(),
            ip_interface: nic_id.to_owned(),
            if_index: Some(Self::if_index(nic_id)),
            managed: true,
            nm_state: if active_connection.is_some() { 100 } else { 30 },
            active_connection,
            ip4_config: None,
            ip6_config: None,
            dhcp4_config: None,
            ipv4_addrs: Vec::new(),
            is_primary_uplink: is_primary,
            global_wifi_enabled: true,
        }
    }

    fn check_write_permit(&self, label: &str, nic_id: &str, permit: &dyn WifiWritePermit) {
        let mut st = self.state.lock().unwrap();
        st.total_writes += 1;
        if let Err(err) = permit.check() {
            st.violations.push(format!(
                "invariant(a): Linux {label} on {nic_id} with invalid permit: {err}"
            ));
        }
        let expected_epoch = self.expected_peer_epoch.load(Ordering::Acquire);
        if permit.peer_epoch() != expected_epoch {
            st.violations.push(format!(
                "invariant(a): Linux {label} on {nic_id} stale peer_epoch={} != {expected_epoch}",
                permit.peer_epoch()
            ));
        }
        if matches!(
            st.nics.get(nic_id),
            Some(LinuxNicLive::UserConnected { .. })
        ) {
            st.violations.push(format!(
                "invariant(b): Linux {label} touched user-connected NIC {nic_id}"
            ));
        }
    }

    pub(super) fn simulate_user_takeover(&self, nic_id: &str, ssid: &str) {
        let mut st = self.state.lock().unwrap();
        if let Some(LinuxNicLive::AgentConnected { ac_path, .. }) = st.nics.get(nic_id).cloned() {
            st.nm_active_agent.remove(&ac_path);
        }
        st.nics.insert(
            nic_id.to_owned(),
            LinuxNicLive::UserConnected {
                ac_path: format!("/org/freedesktop/NetworkManager/ActiveConnection/user_{nic_id}"),
                ssid: ssid.to_owned(),
                ip: Ipv4Addr::new(198, 51, 100, 88),
            },
        );
    }

    pub(super) fn clear_user_takeover(&self, nic_id: &str) {
        let mut st = self.state.lock().unwrap();
        if matches!(
            st.nics.get(nic_id),
            Some(LinuxNicLive::UserConnected { .. })
        ) {
            st.nics
                .insert(nic_id.to_owned(), LinuxNicLive::Disconnected);
        }
    }

    pub(super) fn reset_process_memory_keeping_nm(&self) {
        self.state.lock().unwrap().tracked.clear();
    }
}

impl WifiDirectBackend for SimLinuxBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn inspect_host<'a>(
        &'a self,
        uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
        Box::pin(async move {
            let mut st = self.state.lock().unwrap();
            st.uplink_hint = Some(uplink_hint);
            if st.uplink_mode == LinuxUplinkMode::NmUnavailable {
                return Err(WifiError::NmUnavailable("NetworkManager stopped".into()));
            }
            let primary_uplink = match st.uplink_mode {
                LinuxUplinkMode::Wired => PrimaryUplinkKind::Wired,
                LinuxUplinkMode::Wireless => PrimaryUplinkKind::Wireless,
                LinuxUplinkMode::Unknown | LinuxUplinkMode::NmUnavailable => {
                    PrimaryUplinkKind::Unknown
                }
            };
            let mut interfaces = Vec::new();
            for &nic in &LINUX_NICS {
                let is_primary = st.uplink_mode == LinuxUplinkMode::Wireless && nic == "wlan1";
                let (role, link_state, current_ssid, ipv4_addrs) = if is_primary {
                    (
                        WifiNicRole::UplinkProtected,
                        WifiLinkState::Connected,
                        Some("OfficeMainWiFi".into()),
                        vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
                    )
                } else {
                    match st.nics.get(nic) {
                        Some(LinuxNicLive::UserConnected { ssid, ip, .. }) => (
                            WifiNicRole::BusyUserWifi,
                            WifiLinkState::Connected,
                            Some(ssid.clone()),
                            vec![Ipv4Cidr::new(*ip, 24)],
                        ),
                        Some(LinuxNicLive::AgentConnected { ssid, ip, .. }) => (
                            WifiNicRole::Eligible,
                            WifiLinkState::Connected,
                            Some(ssid.clone()),
                            vec![Ipv4Cidr::new(*ip, 24)],
                        ),
                        _ => (
                            WifiNicRole::Eligible,
                            WifiLinkState::Disconnected,
                            None,
                            Vec::new(),
                        ),
                    }
                };
                interfaces.push(WifiInterfaceInfo {
                    nic_id: nic.into(),
                    display_name: nic.into(),
                    if_index: Some(Self::if_index(nic)),
                    mac_address: Some(format!("02:00:00:00:00:{:02x}", Self::if_index(nic))),
                    is_physical_wifi: true,
                    powered: true,
                    is_primary_uplink: is_primary,
                    role,
                    link_state,
                    current_ssid,
                    ipv4_addrs,
                });
            }
            Ok(WifiHostSnapshot {
                primary_uplink,
                interfaces,
            })
        })
    }

    fn scan<'a>(
        &'a self,
        _nic_id: &'a str,
        _timeout: Duration,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<Vec<ScannedWifiAp>>> {
        Box::pin(async move {
            permit.check()?;
            Ok(Vec::new())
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
        let bssid = req.bssid.unwrap_or("02:00:00:03:00:01").to_owned();
        Box::pin(async move {
            let gate = self.state.lock().unwrap().connect_gate.clone();
            if let Some((started, release)) = gate {
                started.notify_waiters();
                release.notified().await;
            }
            permit.check()?;
            self.check_write_permit("nm_add_and_activate", &nic_id, permit);

            let (default4, default6, dns_servers, ip) = {
                let mut st = self.state.lock().unwrap();
                if st.uplink_mode == LinuxUplinkMode::NmUnavailable {
                    return Err(WifiError::NmUnavailable("NM unavailable".into()));
                }
                let fault = st.next_fault;
                st.next_fault = LinuxIsoFault::None;
                let seq = st.next_conn_seq;
                st.next_conn_seq += 1;
                let ac = format!("/org/freedesktop/NetworkManager/ActiveConnection/wd_{seq}");
                let sp = format!("/org/freedesktop/NetworkManager/Settings/wd_{seq}");
                let cid = format!("lp-agent-wd-{nic_id}-{seq}");
                let ip = if nic_id == "wlan1" {
                    Ipv4Addr::new(192, 0, 2, 21)
                } else {
                    Ipv4Addr::new(192, 0, 2, 22)
                };
                let (d4, d6, dns) = match fault {
                    LinuxIsoFault::None => (false, false, Vec::new()),
                    LinuxIsoFault::Default4Leak => (true, false, Vec::new()),
                    LinuxIsoFault::Default6Leak => (false, true, Vec::new()),
                    LinuxIsoFault::DnsLeak => (false, false, vec!["192.0.2.53".into()]),
                };
                st.nics.insert(
                    nic_id.clone(),
                    LinuxNicLive::AgentConnected {
                        ac_path: ac.clone(),
                        settings_path: sp.clone(),
                        conn_id: cid.clone(),
                        ssid: ssid.clone(),
                        bssid: bssid.clone(),
                        ip,
                        default4: d4,
                        default6: d6,
                        dns_servers: dns.clone(),
                    },
                );
                st.tracked.insert(
                    nic_id.clone(),
                    TrackedNmConnection {
                        active_connection_path: op(&ac),
                        settings_path: op(&sp),
                        connection_id: cid.clone(),
                        connection_uuid: format!("uuid-{cid}"),
                        device_path: op(&Self::dev_path(&nic_id)),
                        ssid: ssid.clone(),
                    },
                );
                st.nm_active_agent.insert(ac, (nic_id.clone(), sp, cid));
                (d4, d6, dns, ip)
            };

            let evidence = LinuxActivationIsolationEvidence {
                default4,
                default6,
                ip4_nameservers: dns_servers,
                ip4_routes: Vec::new(),
                ip6_nameservers: Vec::new(),
                ip6_routes: Vec::new(),
            };
            verify_linux_isolation_evidence(&evidence, Some(Self::if_index(&nic_id)), None)?;
            permit.check()?;
            Ok(WifiLease {
                nic_id: nic_id.clone(),
                interface_name: Some(nic_id.clone()),
                if_index: Some(Self::if_index(&nic_id)),
                ssid,
                bssid: Some(bssid),
                local_ip: ip,
                prefix_len: 24,
                dhcp_server_ip: Some(Ipv4Addr::new(192, 0, 2, 1)),
                gateway_ip: None,
                mock_endpoints: None,
            })
        })
    }

    fn disconnect<'a>(
        &'a self,
        nic_id: &'a str,
        permit: &'a WifiCleanupPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>> {
        let nic_id = nic_id.to_owned();
        Box::pin(async move {
            permit.check()?;
            let plan = {
                let st = self.state.lock().unwrap();
                if st.uplink_mode == LinuxUplinkMode::NmUnavailable {
                    return Err(WifiError::NmUnavailable("NM unavailable".into()));
                }
                let snap = Self::build_manager_snapshot(&st);
                let dev = Self::resolve_device(&st, &nic_id);
                let tracked = st.tracked.get(&nic_id);
                plan_linux_disconnect(&snap, &nic_id, Some(&dev), tracked, st.uplink_hint.as_ref())?
            };

            if plan.outcome == WifiDisconnectOutcome::SupersededByOtherConnection {
                assert!(
                    plan.deactivate.is_empty(),
                    "invariant(b): SupersededByOtherConnection must plan ZERO deactivations"
                );
                let mut st = self.state.lock().unwrap();
                if plan.remove_tracked {
                    st.tracked.remove(&nic_id);
                }
                return Ok(WifiDisconnectOutcome::SupersededByOtherConnection);
            }

            for (ac_path, _settings) in &plan.deactivate {
                self.check_write_permit("nm_deactivate_connection", &nic_id, permit);
                permit.check()?;
                let ac_str = ac_path.as_str();
                let mut st = self.state.lock().unwrap();
                st.nm_active_agent.remove(ac_str);
                if matches!(
                    st.nics.get(&nic_id),
                    Some(LinuxNicLive::AgentConnected { ac_path: cur, .. }) if cur == ac_str
                ) {
                    st.nics.insert(nic_id.clone(), LinuxNicLive::Disconnected);
                }
            }
            if plan.remove_tracked {
                self.state.lock().unwrap().tracked.remove(&nic_id);
            }
            Ok(plan.outcome)
        })
    }

    fn query_status<'a>(
        &'a self,
        nic_id: &'a str,
    ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>> {
        let nic_id = nic_id.to_owned();
        Box::pin(async move {
            let st = self.state.lock().unwrap();
            let (state, lease) = match st.nics.get(&nic_id) {
                Some(LinuxNicLive::AgentConnected {
                    ac_path,
                    ssid,
                    bssid,
                    ip,
                    ..
                }) if st
                    .tracked
                    .get(&nic_id)
                    .is_some_and(|t| t.active_connection_path.as_str() == ac_path.as_str()) =>
                {
                    (
                        WifiLinkState::Connected,
                        Some(WifiLease {
                            nic_id: nic_id.clone(),
                            interface_name: Some(nic_id.clone()),
                            if_index: Some(Self::if_index(&nic_id)),
                            ssid: ssid.clone(),
                            bssid: Some(bssid.clone()),
                            local_ip: *ip,
                            prefix_len: 24,
                            dhcp_server_ip: Some(Ipv4Addr::new(192, 0, 2, 1)),
                            gateway_ip: None,
                            mock_endpoints: None,
                        }),
                    )
                }
                Some(LinuxNicLive::UserConnected { .. })
                | Some(LinuxNicLive::AgentConnected { .. }) => (WifiLinkState::Connected, None),
                _ => (WifiLinkState::Disconnected, None),
            };
            Ok(WifiInterfaceStatus {
                nic_id,
                state,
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
            let (eligible_acs, skipped_protected) = {
                let st = self.state.lock().unwrap();
                if st.uplink_mode == LinuxUplinkMode::NmUnavailable {
                    return Err(WifiError::NmUnavailable("NM unavailable".into()));
                }
                let snap = Self::build_manager_snapshot(&st);
                let excluded_nics = permit.excluded_in_use_nics();
                let excluded_dev_paths: HashSet<String> =
                    excluded_nics.iter().map(|n| Self::dev_path(n)).collect();
                let excluded_ac_paths: HashSet<String> = excluded_nics
                    .iter()
                    .filter_map(|n| {
                        st.tracked
                            .get(n)
                            .map(|t| t.active_connection_path.as_str().to_owned())
                    })
                    .collect();
                let extra_protected = HashSet::new();
                let skipped = count_skipped_leftover_active_connections_excluding_in_use(
                    &snap,
                    &extra_protected,
                    &excluded_ac_paths,
                    &excluded_dev_paths,
                );
                let eligible: Vec<(String, String)> =
                    select_leftover_active_connections_excluding_in_use(
                        &snap,
                        &extra_protected,
                        &excluded_ac_paths,
                        &excluded_dev_paths,
                    )
                    .into_iter()
                    .map(|ac| {
                        let nic = ac
                            .devices
                            .first()
                            .and_then(|d| d.as_str().rsplit('/').next())
                            .unwrap_or("wlan1")
                            .to_owned();
                        (ac.path.as_str().to_owned(), nic)
                    })
                    .collect();
                (eligible, skipped)
            };

            for (ac_path, nic_id) in eligible_acs {
                assert!(
                    !permit.is_nic_in_use(&nic_id),
                    "invariant(b): recovery must NEVER touch excluded in-use NIC {nic_id}"
                );
                self.check_write_permit("nm_recover_deactivate", &nic_id, permit);
                permit.check()?;
                let mut st = self.state.lock().unwrap();
                st.nm_active_agent.remove(&ac_path);
                if matches!(
                    st.nics.get(&nic_id),
                    Some(LinuxNicLive::AgentConnected { ac_path: cur, .. }) if cur == &ac_path
                ) {
                    st.nics.insert(nic_id.clone(), LinuxNicLive::Disconnected);
                }
                if st
                    .tracked
                    .get(&nic_id)
                    .is_some_and(|t| t.active_connection_path.as_str() == ac_path.as_str())
                {
                    st.tracked.remove(&nic_id);
                }
            }

            if skipped_protected > 0 {
                return Err(WifiError::PermissionDenied("存在受保护的残留连接".into()));
            }
            Ok(())
        })
    }
}
