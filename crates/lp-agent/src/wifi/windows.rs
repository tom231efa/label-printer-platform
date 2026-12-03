//! Native Windows Wi-Fi Direct (SoftAP) backend using `wlanapi.dll` temporary profiles and
//! `iphlpapi.dll` secondary-NIC route/DNS isolation with crash-safe recovery.
//!
//! Safety & compatibility invariants:
//! - Runs cleanly in Session 0 (`LocalSystem` Windows Service) as well as interactive sessions.
//! - Every OS NIC mutation (`scan`, `connect`, `disconnect`, `recover_leftover_state`) requires a
//!   pool-minted permit plus [`crate::wifi::pool::PoolWriteCap`], attaches a
//!   [`crate::wifi::permit::CancelOnDrop`] cancellation guard before entering `spawn_blocking`,
//!   and re-checks `permit.check()` before every Win32 write and across 50 ms wait slices.
//! - Uses `wlan_connection_mode_temporary_profile` exclusively: zero permanent OS Wi-Fi profiles
//!   are ever created, modified, or deleted.

#![cfg(windows)]

use crate::{
    state::default_state_dir,
    wifi::{
        UplinkHint, WifiConnectRequest, WifiDirectBackend, WifiDisconnectOutcome, WifiError,
        WifiFuture, WifiHostSnapshot, WifiInterfaceStatus, WifiLease, WifiLinkState, WifiNicRole,
        WifiResult,
        permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit, WifiWritePermit},
        pool::PoolWriteCap,
        windows_connect_flow::{execute_guarded_windows_connect, execute_guarded_windows_scan},
        windows_ip::{
            WindowsDnsSnapshot, WindowsIpInterfaceSnapshot, WindowsNicRestoreStore,
            canonical_nic_key,
            guard::{
                UplinkHintCache, UplinkProtectionSnapshot, WindowsAssociationMatch,
                WindowsExpectedAssociation, WindowsLiveAssociation, WindowsNicOps,
                WindowsRestoreOpOutcome, classify_windows_live_association,
                execute_guarded_disconnect, execute_guarded_recover, guard_windows_location_probe,
            },
            select_best_dhcp_ipv4,
        },
        windows_ip_native::{
            delete_default_routes_for_interface, query_adapter_ip_snapshots,
            snapshot_uplink_protection, snapshot_uplink_protection_with_wlan,
        },
        windows_profile::{
            RawGuid, build_temporary_profile_xml_with_name, build_unique_temp_profile_name,
            format_bssid, format_guid, map_wlan_interface_state, parse_bssid, parse_guid,
        },
        windows_wlan_native::{
            WlanHandle, ZeroizingWideBuf, enum_wlan_interfaces,
            probe_cached_available_network_count, query_current_association, query_radio_powered,
        },
        windows_wlan_ops::{
            AcmWaitTracker, LiveConnectOps, LiveScanOps, restore_dns_setting, restore_ip_setting,
            wlan_disconnect,
        },
    },
};
use lp_agent_proto::{ScannedWifiAp, WifiSecurityKind};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

static DEFAULT_STATE_DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

/// Overrides the default `state_dir` used by [`WindowsWifiDirectBackend::default`].
pub fn set_default_state_dir(dir: PathBuf) {
    *DEFAULT_STATE_DIR
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("windows wifi state dir lock") = Some(dir);
}

/// Resolves the effective state directory for [`WindowsWifiDirectBackend::default`].
pub fn resolve_default_state_dir() -> PathBuf {
    if let Some(dir) = DEFAULT_STATE_DIR
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
    {
        return dir;
    }
    default_state_dir()
}

struct ManagedConnection {
    profile_name: String,
    ssid: String,
    bssid: Option<String>,
    if_index: u32,
    _bg_scan_hold: WlanHandle,
}

/// Native Windows implementation of [`WifiDirectBackend`].
#[derive(Clone)]
pub struct WindowsWifiDirectBackend {
    state_dir: Arc<Mutex<PathBuf>>,
    managed: Arc<Mutex<HashMap<String, ManagedConnection>>>,
    uplink_hint_cache: UplinkHintCache,
}

impl Default for WindowsWifiDirectBackend {
    fn default() -> Self {
        Self::new(resolve_default_state_dir())
    }
}

struct WindowsLiveNicOps<'a> {
    backend: &'a WindowsWifiDirectBackend,
    permit: &'a dyn WifiWritePermit,
}

impl WindowsNicOps for WindowsLiveNicOps<'_> {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        snapshot_uplink_protection(hint)
    }

    fn query_current_association(&self, canonical_nic: &str) -> WindowsLiveAssociation {
        let key = canonical_nic_key(canonical_nic);
        let Some(raw_guid) = parse_guid(&key) else {
            return WindowsLiveAssociation::Disconnected;
        };
        let handle = match WlanHandle::open() {
            Ok(h) => h,
            Err(err) => return WindowsLiveAssociation::Unverifiable(err.to_string()),
        };
        query_current_association(&handle, raw_guid, &key)
    }

    fn disconnect_wlan(&self, canonical_nic: &str) -> WifiResult<()> {
        let key = canonical_nic_key(canonical_nic);
        let Some(raw_guid) = parse_guid(&key) else {
            return Err(WifiError::NicNotFound(key));
        };
        let handle = WlanHandle::open()?;
        wlan_disconnect(&handle, raw_guid, &key, self.permit)?;
        self.backend
            .managed
            .lock()
            .expect("windows wifi managed lock")
            .remove(&key);
        Ok(())
    }

    fn delete_default_routes(&self, if_index: u32) {
        let _ = delete_default_routes_for_interface(if_index, self.permit);
    }

    fn restore_ip(
        &self,
        if_index: u32,
        canonical_nic: &str,
        settings: &WindowsIpInterfaceSnapshot,
    ) -> WindowsRestoreOpOutcome {
        restore_ip_setting(if_index, canonical_nic, settings, self.permit)
    }

    fn restore_dns(
        &self,
        canonical_nic: &str,
        settings: &WindowsDnsSnapshot,
    ) -> WindowsRestoreOpOutcome {
        match parse_guid(canonical_nic) {
            Some(raw_guid) => restore_dns_setting(raw_guid, canonical_nic, settings, self.permit),
            None => WindowsRestoreOpOutcome::MissingInterface,
        }
    }
}

impl WindowsWifiDirectBackend {
    /// Creates a Windows Wi-Fi Direct backend persisting recovery snapshots inside `state_dir`.
    pub fn new(state_dir: impl Into<PathBuf>) -> Self {
        Self {
            state_dir: Arc::new(Mutex::new(state_dir.into())),
            managed: Arc::new(Mutex::new(HashMap::new())),
            uplink_hint_cache: UplinkHintCache::new(),
        }
    }

    pub fn state_dir(&self) -> PathBuf {
        self.state_dir
            .lock()
            .expect("windows wifi state dir lock")
            .clone()
    }

    fn restore_store(&self) -> WindowsNicRestoreStore {
        WindowsNicRestoreStore::new(self.state_dir())
    }

    /// Read-only probe of cached available networks via `WlanGetAvailableNetworkList` (without
    /// issuing `WlanScan`) to inspect whether Windows Location Services permit `wlanapi` queries.
    pub fn probe_location_permission_on_nic(&self, nic_id: &str) -> WifiResult<usize> {
        let raw_guid =
            parse_guid(nic_id).ok_or_else(|| WifiError::NicNotFound(nic_id.to_owned()))?;
        let canonical = format_guid(raw_guid);
        let hint = self.uplink_hint_cache.effective(None);
        let snap = snapshot_uplink_protection(&hint);
        let _ = guard_windows_location_probe(&canonical, snap.as_ref().map_err(Clone::clone))?;

        let handle = WlanHandle::open()?;
        probe_cached_available_network_count(&handle, raw_guid, &canonical)
    }

    fn inspect_host_blocking(&self, uplink_hint: UplinkHint) -> WifiResult<WifiHostSnapshot> {
        let handle = WlanHandle::open()?;
        let raw_ifaces = enum_wlan_interfaces(&handle)?;
        self.uplink_hint_cache.replace(&uplink_hint);
        let wlan_nic_ids: HashSet<String> = raw_ifaces
            .iter()
            .map(|iface| canonical_nic_key(&format_guid(iface.guid)))
            .collect();
        let snap = snapshot_uplink_protection_with_wlan(&uplink_hint, wlan_nic_ids)?;

        let managed_meta: HashMap<String, (String, String, Option<String>)> = self
            .managed
            .lock()
            .expect("windows wifi managed lock")
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    (v.profile_name.clone(), v.ssid.clone(), v.bssid.clone()),
                )
            })
            .collect();

        let mut out = Vec::with_capacity(raw_ifaces.len());
        for iface in raw_ifaces {
            let nic_id = format_guid(iface.guid);
            let radio_powered = query_radio_powered(&handle, iface.guid, iface.state);
            let link_state = map_wlan_interface_state(iface.state);
            let (live_ssid, occupied_by_other) = if link_state == WifiLinkState::Connected {
                let live = query_current_association(&handle, iface.guid, &nic_id);
                let expected =
                    managed_meta
                        .get(&nic_id)
                        .map(|(p, s, b)| WindowsExpectedAssociation {
                            profile_name: Some(p.as_str()),
                            ssid: Some(s.as_str()),
                            bssid: b.as_deref(),
                        });
                let is_agent = expected.as_ref().is_some_and(|exp| {
                    classify_windows_live_association(&live, exp)
                        == WindowsAssociationMatch::MatchesAgent
                });
                let ssid = match live {
                    WindowsLiveAssociation::Associated { ssid, .. } if !ssid.is_empty() => {
                        Some(ssid)
                    }
                    _ => None,
                };
                (ssid, !is_agent)
            } else {
                (None, false)
            };
            let mut info = snap.merge_wlan_interface(
                nic_id,
                iface.description,
                iface.state,
                radio_powered,
                live_ssid,
            );
            if occupied_by_other && info.role == WifiNicRole::Eligible {
                info.role = WifiNicRole::BusyUserWifi;
            }
            out.push(info);
        }
        let primary_uplink = snap.classify_primary_uplink(&snap.wlan_nic_ids);
        Ok(WifiHostSnapshot {
            primary_uplink,
            interfaces: out,
        })
    }

    fn scan_blocking(
        &self,
        nic_id: &str,
        timeout: Duration,
        permit: &WifiPermitLease,
    ) -> WifiResult<Vec<ScannedWifiAp>> {
        permit.check()?;
        let raw_guid =
            parse_guid(nic_id).ok_or_else(|| WifiError::NicNotFound(nic_id.to_owned()))?;
        let canonical = format_guid(raw_guid);
        let hint = self.uplink_hint_cache.effective(None);
        let handle = WlanHandle::open()?;
        let ops = LiveScanOps {
            raw_guid,
            handle: &handle,
            rx: RefCell::new(None),
        };
        execute_guarded_windows_scan(&canonical, &hint, timeout, permit, &ops)
    }

    #[allow(clippy::too_many_arguments)]
    fn connect_blocking(
        &self,
        nic_id: &str,
        ssid: &str,
        bssid: Option<&str>,
        security: WifiSecurityKind,
        passphrase: Option<&lp_agent_proto::SecretPassphrase>,
        timeout: Duration,
        uplink_hint: &UplinkHint,
        permit: &WifiPermitLease,
    ) -> WifiResult<WifiLease> {
        permit.check()?;
        let raw_guid =
            parse_guid(nic_id).ok_or_else(|| WifiError::NicNotFound(nic_id.to_owned()))?;
        let canonical = format_guid(raw_guid);
        let desired_bssid = bssid.and_then(parse_bssid);

        let profile_name = build_unique_temp_profile_name(ssid);
        let profile_xml = build_temporary_profile_xml_with_name(
            ssid,
            profile_name.clone(),
            security,
            passphrase,
        )?;
        let profile_wide = ZeroizingWideBuf::from_str(profile_xml.as_str());
        self.uplink_hint_cache.replace(uplink_hint);

        let handle = WlanHandle::open()?;
        let desired_bssid_str = desired_bssid.map(format_bssid);
        let lease = {
            let ops = LiveConnectOps {
                raw_guid,
                ssid,
                profile_name: profile_xml.profile_name(),
                desired_bssid: desired_bssid_str.clone(),
                profile_wide: &profile_wide,
                restore_store: self.restore_store(),
                handle: &handle,
                notif: RefCell::new(None),
                acm_tracker: RefCell::new(AcmWaitTracker::new()),
            };
            execute_guarded_windows_connect(
                &canonical,
                ssid,
                desired_bssid,
                desired_bssid_str,
                timeout,
                uplink_hint,
                permit,
                &ops,
            )?
        };
        // Query live BSSID if the OS associated without explicit desired BSSID so restore records
        // and `self.managed` carry the exact live association fingerprint.
        let live_bssid = match query_current_association(&handle, raw_guid, &canonical) {
            WindowsLiveAssociation::Associated { bssid, .. } if bssid.is_some() => bssid,
            _ => lease.bssid.clone(),
        };
        if live_bssid.is_some() {
            let _ = self.restore_store().update_association_metadata(
                &canonical,
                Some(profile_name.clone()),
                Some(lease.ssid.clone()),
                live_bssid.clone(),
            );
        }
        let if_index = lease.if_index.unwrap_or(0);
        self.managed
            .lock()
            .expect("windows wifi managed lock")
            .insert(
                canonical,
                ManagedConnection {
                    profile_name,
                    ssid: lease.ssid.clone(),
                    bssid: live_bssid,
                    if_index,
                    _bg_scan_hold: handle,
                },
            );
        Ok(lease)
    }

    fn disconnect_and_restore_nic_blocking(
        &self,
        raw_guid: RawGuid,
        permit: &WifiCleanupPermit,
    ) -> WifiResult<WifiDisconnectOutcome> {
        permit.check()?;
        let canonical = format_guid(raw_guid);
        let managed_meta = self
            .managed
            .lock()
            .expect("windows wifi managed lock")
            .get(&canonical)
            .map(|c| {
                (
                    c.profile_name.clone(),
                    c.ssid.clone(),
                    c.bssid.clone(),
                    c.if_index,
                )
            });
        let is_agent_managed = managed_meta.is_some();
        let known_if = managed_meta
            .as_ref()
            .map(|(_, _, _, idx)| *idx)
            .filter(|&i| i != 0);
        let permit_ssid = permit.record().ssid();
        let expected = WindowsExpectedAssociation {
            profile_name: managed_meta.as_ref().map(|(p, _, _, _)| p.as_str()),
            ssid: managed_meta
                .as_ref()
                .map(|(_, s, _, _)| s.as_str())
                .or((!permit_ssid.is_empty()).then_some(permit_ssid)),
            bssid: managed_meta.as_ref().and_then(|(_, _, b, _)| b.as_deref()),
        };
        let restore_store = self.restore_store();
        let ops = WindowsLiveNicOps {
            backend: self,
            permit,
        };
        let outcome = execute_guarded_disconnect(
            &canonical,
            known_if,
            is_agent_managed,
            false,
            expected,
            None,
            &self.uplink_hint_cache,
            &restore_store,
            permit,
            &ops,
        )?;
        self.managed
            .lock()
            .expect("windows wifi managed lock")
            .remove(&canonical);
        Ok(outcome)
    }

    fn query_status_blocking(&self, nic_id: &str) -> WifiResult<WifiInterfaceStatus> {
        let raw_guid =
            parse_guid(nic_id).ok_or_else(|| WifiError::NicNotFound(nic_id.to_owned()))?;
        let canonical = format_guid(raw_guid);
        let handle = WlanHandle::open()?;
        let ifaces = enum_wlan_interfaces(&handle)?;
        let Some(iface) = ifaces.into_iter().find(|i| i.guid == raw_guid) else {
            self.managed
                .lock()
                .expect("windows wifi managed lock")
                .remove(&canonical);
            return Err(WifiError::NicNotFound(canonical));
        };

        let link_state = map_wlan_interface_state(iface.state);
        if link_state != WifiLinkState::Connected {
            self.managed
                .lock()
                .expect("windows wifi managed lock")
                .remove(&canonical);
            return Ok(WifiInterfaceStatus {
                nic_id: canonical,
                state: link_state,
                lease: None,
            });
        }

        let tracked_meta = self
            .managed
            .lock()
            .expect("windows wifi managed lock")
            .get(&canonical)
            .map(|c| {
                (
                    c.profile_name.clone(),
                    c.ssid.clone(),
                    c.bssid.clone(),
                    c.if_index,
                )
            });

        // Never synthesize a lease from cached `self.managed` + IP alone: verify live OS
        // association via `WlanQueryInterface(wlan_intf_opcode_current_connection)` first.
        let live_assoc = query_current_association(&handle, raw_guid, &canonical);
        let lease = if let Some((profile_name, expected_ssid, expected_bssid, tracked_if_index)) =
            tracked_meta
        {
            let expected = WindowsExpectedAssociation {
                profile_name: Some(profile_name.as_str()),
                ssid: Some(expected_ssid.as_str()),
                bssid: expected_bssid.as_deref(),
            };
            match classify_windows_live_association(&live_assoc, &expected) {
                WindowsAssociationMatch::MatchesAgent => {
                    if let WindowsLiveAssociation::Associated {
                        ssid: live_ssid,
                        bssid: live_bssid,
                        ..
                    } = live_assoc
                    {
                        let adapters = query_adapter_ip_snapshots()?;
                        adapters
                            .iter()
                            .find(|a| a.nic_id.eq_ignore_ascii_case(&canonical))
                            .and_then(|adapter| {
                                let cidr = select_best_dhcp_ipv4(&adapter.ipv4_addrs)?;
                                Some(WifiLease {
                                    nic_id: canonical.clone(),
                                    interface_name: (!adapter.friendly_name.is_empty())
                                        .then(|| adapter.friendly_name.clone()),
                                    if_index: Some(if adapter.if_index != 0 {
                                        adapter.if_index
                                    } else {
                                        tracked_if_index
                                    }),
                                    ssid: live_ssid,
                                    bssid: live_bssid,
                                    local_ip: cidr.addr,
                                    prefix_len: cidr.prefix_len,
                                    dhcp_server_ip: adapter.dhcp_server_ip,
                                    gateway_ip: adapter.gateway_ips.first().copied(),
                                    mock_endpoints: None,
                                })
                            })
                    } else {
                        None
                    }
                }
                WindowsAssociationMatch::SupersededByOther
                | WindowsAssociationMatch::AlreadyDisconnected => {
                    self.managed
                        .lock()
                        .expect("windows wifi managed lock")
                        .remove(&canonical);
                    None
                }
                WindowsAssociationMatch::Unverifiable => None,
            }
        } else {
            None
        };

        Ok(WifiInterfaceStatus {
            nic_id: canonical,
            state: link_state,
            lease,
        })
    }

    fn recover_leftover_state_blocking(&self, permit: &WifiRecoveryPermit) -> WifiResult<()> {
        permit.check()?;
        let mut excluded_in_use: HashSet<String> = permit
            .excluded_in_use_nics()
            .iter()
            .map(|id| canonical_nic_key(id))
            .collect();
        for nic_id in self
            .managed
            .lock()
            .expect("windows wifi managed lock")
            .keys()
        {
            excluded_in_use.insert(canonical_nic_key(nic_id));
        }
        let restore_store = self.restore_store();
        let ops = WindowsLiveNicOps {
            backend: self,
            permit,
        };
        execute_guarded_recover(
            &excluded_in_use,
            &self.uplink_hint_cache,
            &restore_store,
            permit,
            &ops,
        )
    }
}

impl WifiDirectBackend for WindowsWifiDirectBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn inspect_host<'a>(
        &'a self,
        uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || this.inspect_host_blocking(uplink_hint))
                .await
                .map_err(|err| WifiError::Io(format!("枚举无线网卡线程异常：{err}")))?
        })
    }

    fn scan<'a>(
        &'a self,
        nic_id: &'a str,
        timeout: Duration,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<Vec<ScannedWifiAp>>> {
        let this = self.clone();
        let nic = nic_id.to_owned();
        let (worker_permit, mut cancel_guard) = permit.with_cancel_on_drop();
        Box::pin(async move {
            let res = tokio::task::spawn_blocking(move || {
                this.scan_blocking(&nic, timeout, &worker_permit)
            })
            .await
            .map_err(|err| WifiError::Io(format!("扫描无线网络线程异常：{err}")))?;
            cancel_guard.defuse();
            res
        })
    }

    fn connect<'a>(
        &'a self,
        req: WifiConnectRequest<'a>,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiLease>> {
        let this = self.clone();
        let nic = req.nic_id.to_owned();
        let ssid = req.ssid.to_owned();
        let bssid = req.bssid.map(str::to_owned);
        let security = req.security;
        let passphrase = req.passphrase.cloned();
        let timeout = req.timeout;
        let uplink_hint = req.uplink_hint.clone();
        let (worker_permit, mut cancel_guard) = permit.with_cancel_on_drop();
        Box::pin(async move {
            let res = tokio::task::spawn_blocking(move || {
                this.connect_blocking(
                    &nic,
                    &ssid,
                    bssid.as_deref(),
                    security,
                    passphrase.as_ref(),
                    timeout,
                    &uplink_hint,
                    &worker_permit,
                )
            })
            .await
            .map_err(|err| WifiError::Io(format!("无线直连线程异常：{err}")))?;
            cancel_guard.defuse();
            res
        })
    }

    fn disconnect<'a>(
        &'a self,
        nic_id: &'a str,
        permit: &'a WifiCleanupPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>> {
        let this = self.clone();
        let nic = nic_id.to_owned();
        let (worker_permit, mut cancel_guard) = permit.with_cancel_on_drop();
        Box::pin(async move {
            let res = tokio::task::spawn_blocking(move || {
                let raw_guid =
                    parse_guid(&nic).ok_or_else(|| WifiError::NicNotFound(nic.clone()))?;
                this.disconnect_and_restore_nic_blocking(raw_guid, &worker_permit)
            })
            .await
            .map_err(|err| WifiError::Io(format!("断开无线直连线程异常：{err}")))?;
            cancel_guard.defuse();
            res
        })
    }

    fn query_status<'a>(
        &'a self,
        nic_id: &'a str,
    ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>> {
        let this = self.clone();
        let nic = nic_id.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || this.query_status_blocking(&nic))
                .await
                .map_err(|err| WifiError::Io(format!("查询无线网卡状态线程异常：{err}")))?
        })
    }

    fn recover_leftover_state<'a>(
        &'a self,
        permit: &'a WifiRecoveryPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<()>> {
        let this = self.clone();
        let (worker_permit, mut cancel_guard) = permit.with_cancel_on_drop();
        Box::pin(async move {
            let res = tokio::task::spawn_blocking(move || {
                this.recover_leftover_state_blocking(&worker_permit)
            })
            .await
            .map_err(|err| WifiError::Io(format!("恢复无线网卡隔离状态线程异常：{err}")))?;
            cancel_guard.defuse();
            res
        })
    }

    fn configure_state_dir(&self, state_dir: &Path) {
        *self.state_dir.lock().expect("windows wifi state dir lock") = state_dir.to_path_buf();
    }
}
