//! Pure-logic Windows `WifiDirectBackend` fixture for the randomized NIC safety state machine.
//!
//! Wires `execute_guarded_windows_connect`, `execute_guarded_disconnect`, `execute_guarded_recover`,
//! and on-disk `WindowsNicRestoreStore` directly into `WifiConnectionPool`.

#[path = "r3c_sm_windows_ops.rs"]
mod ops;

use self::ops::{SimWinCleanupOps, SimWinConnectOps};
use crate::wifi::{
    Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiConnectRequest, WifiDirectBackend,
    WifiDisconnectOutcome, WifiError, WifiFuture, WifiHostSnapshot, WifiInterfaceInfo,
    WifiInterfaceStatus, WifiLease, WifiLinkState, WifiNicRole, WifiResult,
    permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit, WifiWritePermit},
    pool::PoolWriteCap,
    windows_connect_flow::execute_guarded_windows_connect,
    windows_ip::{
        AdapterIpSnapshot, DefaultRouteEntry, DefaultRouteV6Entry, IF_TYPE_IEEE80211_CONST,
        Ipv4CidrSerde, WindowsNicRestoreStore,
        guard::{
            UplinkHintCache, UplinkProtectionSnapshot, WindowsExpectedAssociation,
            execute_guarded_disconnect, execute_guarded_recover,
        },
    },
    windows_profile::build_unique_temp_profile_name,
};
use lp_agent_proto::ScannedWifiAp;
use std::{
    collections::{BTreeMap, HashSet},
    net::{Ipv4Addr, Ipv6Addr},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

pub(super) const ETH_GUID: &str = "{EEEEEEEE-EEEE-EEEE-EEEE-EEEEEEEEEEEE}";
pub(super) const NIC1_GUID: &str = "{11111111-1111-1111-1111-111111111111}";
pub(super) const NIC2_GUID: &str = "{22222222-2222-2222-2222-222222222222}";
pub(super) const NICS: [&str; 2] = [NIC1_GUID, NIC2_GUID];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WinUplinkMode {
    Wired,
    Wireless,
    Unknown,
    InspectTimeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IsolationFault {
    None,
    MissingDnsBaseline,
    BaselineError,
    ApplyIpError,
    ApplyDnsError,
    DeleteDefaultRoutesError,
    Ipv6DefaultRouteLeak,
    ReapplyDnsError,
}

#[derive(Debug, Clone)]
pub(super) enum NicLiveState {
    Disconnected,
    AgentAssociated {
        profile: String,
        ssid: String,
        bssid: String,
        ip: Ipv4Addr,
        isolated_ip: bool,
        isolated_dns: bool,
        deleted_default_routes: bool,
        reapplied_dns: bool,
        ipv6_leak: bool,
    },
    UserAssociated {
        ssid: String,
        ip: Ipv4Addr,
    },
}

pub(super) struct SimWinState {
    pub(super) uplink_mode: WinUplinkMode,
    pub(super) nics: BTreeMap<String, NicLiveState>,
    pub(super) next_fault: IsolationFault,
    pub(super) connect_gate: Option<(Arc<Notify>, Arc<Notify>)>,
    pub(super) violations: Vec<String>,
    pub(super) total_writes: usize,
}

#[derive(Clone)]
pub(super) struct SimWindowsBackend {
    pub(super) state: Arc<Mutex<SimWinState>>,
    pub(super) restore_store: WindowsNicRestoreStore,
    pub(super) hint_cache: Arc<UplinkHintCache>,
    expected_peer_epoch: Arc<AtomicU64>,
}

impl SimWindowsBackend {
    pub(super) fn new(state_dir: PathBuf, expected_peer_epoch: Arc<AtomicU64>) -> Self {
        let mut nics = BTreeMap::new();
        nics.insert(NIC1_GUID.to_owned(), NicLiveState::Disconnected);
        nics.insert(NIC2_GUID.to_owned(), NicLiveState::Disconnected);
        Self {
            state: Arc::new(Mutex::new(SimWinState {
                uplink_mode: WinUplinkMode::Wired,
                nics,
                next_fault: IsolationFault::None,
                connect_gate: None,
                violations: Vec::new(),
                total_writes: 0,
            })),
            restore_store: WindowsNicRestoreStore::new(state_dir),
            hint_cache: Arc::new(UplinkHintCache::default()),
            expected_peer_epoch,
        }
    }

    pub(super) fn nic_if_index(nic_id: &str) -> u32 {
        if nic_id == NIC1_GUID { 21 } else { 22 }
    }

    pub(super) fn build_uplink_snapshot(
        st: &SimWinState,
        hint: &UplinkHint,
        ipv6_leak_nic: Option<&str>,
    ) -> UplinkProtectionSnapshot {
        let mut adapters = Vec::new();
        let mut routes_v4 = Vec::new();
        let mut routes_v6 = Vec::new();
        let best_if = match st.uplink_mode {
            WinUplinkMode::Wired => {
                let ip = hint
                    .platform_local_ip
                    .unwrap_or(Ipv4Addr::new(203, 0, 113, 10));
                adapters.push(
                    AdapterIpSnapshot {
                        nic_id: ETH_GUID.into(),
                        friendly_name: "Ethernet".into(),
                        description: "Intel Ethernet".into(),
                        if_index: 10,
                        ipv6_if_index: 10,
                        if_type: 6,
                        oper_up: true,
                        mac_address: Some("02:00:00:00:00:01".into()),
                        ipv4_addrs: vec![Ipv4CidrSerde {
                            addr: ip,
                            prefix_len: 24,
                        }],
                        ipv4_metric: 25,
                        ipv6_metric: 25,
                        ..AdapterIpSnapshot::default()
                    }
                    .with_physical_wired_proof(),
                );
                routes_v4.push(DefaultRouteEntry {
                    if_index: 10,
                    next_hop: Ipv4Addr::new(203, 0, 113, 1),
                    route_metric: 0,
                    interface_metric: 25,
                });
                Some(10)
            }
            WinUplinkMode::Wireless => {
                adapters.push(AdapterIpSnapshot {
                    nic_id: NIC1_GUID.into(),
                    friendly_name: "Wi-Fi 1".into(),
                    description: "Wi-Fi 1 Adapter".into(),
                    if_index: 21,
                    ipv6_if_index: 21,
                    if_type: IF_TYPE_IEEE80211_CONST,
                    oper_up: true,
                    mac_address: Some("02:00:00:00:00:21".into()),
                    ipv4_addrs: vec![Ipv4CidrSerde {
                        addr: Ipv4Addr::new(203, 0, 113, 10),
                        prefix_len: 24,
                    }],
                    ipv4_metric: 25,
                    ipv6_metric: 25,
                    ..AdapterIpSnapshot::default()
                });
                routes_v4.push(DefaultRouteEntry {
                    if_index: 21,
                    next_hop: Ipv4Addr::new(203, 0, 113, 1),
                    route_metric: 0,
                    interface_metric: 25,
                });
                Some(21)
            }
            WinUplinkMode::Unknown | WinUplinkMode::InspectTimeout => None,
        };

        for &nic in &NICS {
            if adapters.iter().any(|a| a.nic_id == nic) {
                continue;
            }
            let if_index = Self::nic_if_index(nic);
            let ip_opt = match st.nics.get(nic) {
                Some(NicLiveState::AgentAssociated { ip, .. })
                | Some(NicLiveState::UserAssociated { ip, .. }) => Some(*ip),
                _ => None,
            };
            adapters.push(AdapterIpSnapshot {
                nic_id: nic.into(),
                friendly_name: format!("Wi-Fi {if_index}"),
                description: format!("Wi-Fi {if_index} Adapter"),
                if_index,
                ipv6_if_index: if_index,
                if_type: IF_TYPE_IEEE80211_CONST,
                oper_up: true,
                mac_address: Some(format!("02:00:00:00:00:{if_index:02x}")),
                ipv4_addrs: ip_opt
                    .map(|addr| {
                        vec![Ipv4CidrSerde {
                            addr,
                            prefix_len: 24,
                        }]
                    })
                    .unwrap_or_default(),
                ipv4_metric: 50,
                ipv6_metric: 50,
                ..AdapterIpSnapshot::default()
            });
        }

        if let Some(leak_nic) = ipv6_leak_nic {
            routes_v6.push(DefaultRouteV6Entry {
                if_index: Self::nic_if_index(leak_nic),
                next_hop: Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 2),
                route_metric: 0,
                interface_metric: 50,
            });
        }
        UplinkProtectionSnapshot::build_with_v6(
            hint.clone(),
            adapters,
            routes_v4,
            routes_v6,
            best_if,
        )
    }

    pub(super) fn record_write_and_check_permit(
        &self,
        label: &str,
        nic_id: &str,
        permit: &dyn WifiWritePermit,
    ) {
        let mut st = self.state.lock().unwrap();
        st.total_writes += 1;
        if let Err(err) = permit.check() {
            st.violations.push(format!(
                "invariant(a): {label} wrote on {nic_id} with invalid permit: {err}"
            ));
        }
        let expected_epoch = self.expected_peer_epoch.load(Ordering::Acquire);
        if permit.peer_epoch() != expected_epoch {
            st.violations.push(format!(
                "invariant(a): {label} wrote on {nic_id} with stale peer_epoch={} != live={expected_epoch}",
                permit.peer_epoch()
            ));
        }
        if matches!(
            st.nics.get(nic_id),
            Some(NicLiveState::UserAssociated { .. })
        ) {
            st.violations.push(format!(
                "invariant(b): {label} touched user-associated NIC {nic_id}"
            ));
        }
    }

    pub(super) fn simulate_user_takeover(&self, nic_id: &str, ssid: &str) {
        self.state.lock().unwrap().nics.insert(
            nic_id.to_owned(),
            NicLiveState::UserAssociated {
                ssid: ssid.to_owned(),
                ip: Ipv4Addr::new(198, 51, 100, 77),
            },
        );
    }

    pub(super) fn clear_user_takeover(&self, nic_id: &str) {
        let mut st = self.state.lock().unwrap();
        if matches!(
            st.nics.get(nic_id),
            Some(NicLiveState::UserAssociated { .. })
        ) {
            st.nics
                .insert(nic_id.to_owned(), NicLiveState::Disconnected);
        }
    }

    pub(super) fn live_agent_connected_count(&self) -> usize {
        self.state
            .lock()
            .unwrap()
            .nics
            .values()
            .filter(|s| matches!(s, NicLiveState::AgentAssociated { .. }))
            .count()
    }
}

impl WifiDirectBackend for SimWindowsBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn inspect_host<'a>(
        &'a self,
        uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
        Box::pin(async move {
            self.hint_cache.replace(&uplink_hint);
            let st = self.state.lock().unwrap();
            if st.uplink_mode == WinUplinkMode::InspectTimeout {
                return Err(WifiError::Timeout("inspect_host timeout".into()));
            }
            let primary_uplink = match st.uplink_mode {
                WinUplinkMode::Wired => PrimaryUplinkKind::Wired,
                WinUplinkMode::Wireless => PrimaryUplinkKind::Wireless,
                WinUplinkMode::Unknown | WinUplinkMode::InspectTimeout => {
                    PrimaryUplinkKind::Unknown
                }
            };
            let mut interfaces = Vec::new();
            for &nic in &NICS {
                let if_index = Self::nic_if_index(nic);
                let is_primary = st.uplink_mode == WinUplinkMode::Wireless && nic == NIC1_GUID;
                let (role, link_state, current_ssid, ipv4_addrs) = if is_primary {
                    (
                        WifiNicRole::UplinkProtected,
                        WifiLinkState::Connected,
                        Some("OfficeMainWiFi".into()),
                        vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
                    )
                } else {
                    match st.nics.get(nic) {
                        Some(NicLiveState::UserAssociated { ssid, ip }) => (
                            WifiNicRole::BusyUserWifi,
                            WifiLinkState::Connected,
                            Some(ssid.clone()),
                            vec![Ipv4Cidr::new(*ip, 24)],
                        ),
                        Some(NicLiveState::AgentAssociated { ssid, ip, .. }) => (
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
                    display_name: format!("Wi-Fi {if_index}"),
                    if_index: Some(if_index),
                    mac_address: Some(format!("02:00:00:00:00:{if_index:02x}")),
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
        let bssid = req.bssid.unwrap_or("02:00:00:02:00:01").to_owned();
        let timeout = req.timeout;
        Box::pin(async move {
            let gate = self.state.lock().unwrap().connect_gate.clone();
            if let Some((started, release)) = gate {
                started.notify_waiters();
                release.notified().await;
            }
            permit.check()?;
            let fault = {
                let mut st = self.state.lock().unwrap();
                let f = st.next_fault;
                st.next_fault = IsolationFault::None;
                f
            };
            let profile_name = build_unique_temp_profile_name(&ssid);
            let hint = self.hint_cache.effective(None);
            let ops = SimWinConnectOps {
                backend: self.clone(),
                nic_id: nic_id.clone(),
                profile_name,
                ssid: ssid.clone(),
                bssid: bssid.clone(),
                fault,
                isolated_ip: Mutex::new(false),
                isolated_dns: Mutex::new(false),
                after_dhcp: Mutex::new(false),
            };
            execute_guarded_windows_connect(
                &nic_id,
                &ssid,
                None,
                Some(bssid),
                timeout,
                &hint,
                permit,
                &ops,
            )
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
            let ops = SimWinCleanupOps {
                backend: self,
                permit,
            };
            let expected = WindowsExpectedAssociation {
                profile_name: None,
                ssid: Some(permit.record().ssid()),
                bssid: None,
            };
            execute_guarded_disconnect(
                &nic_id,
                Some(Self::nic_if_index(&nic_id)),
                true,
                false,
                expected,
                None,
                &self.hint_cache,
                &self.restore_store,
                permit,
                &ops,
            )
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
                Some(NicLiveState::AgentAssociated {
                    ssid, bssid, ip, ..
                }) => (
                    WifiLinkState::Connected,
                    Some(WifiLease {
                        nic_id: nic_id.clone(),
                        interface_name: Some(nic_id.clone()),
                        if_index: Some(Self::nic_if_index(&nic_id)),
                        ssid: ssid.clone(),
                        bssid: Some(bssid.clone()),
                        local_ip: *ip,
                        prefix_len: 24,
                        dhcp_server_ip: Some(Ipv4Addr::new(192, 0, 2, 1)),
                        gateway_ip: None,
                        mock_endpoints: None,
                    }),
                ),
                Some(NicLiveState::UserAssociated { .. }) => (WifiLinkState::Connected, None),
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
            let ops = SimWinCleanupOps {
                backend: self,
                permit,
            };
            let excluded: HashSet<String> = permit.excluded_in_use_nics().iter().cloned().collect();
            execute_guarded_recover(
                &excluded,
                &self.hint_cache,
                &self.restore_store,
                permit,
                &ops,
            )
        })
    }
}
