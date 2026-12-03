//! Permit-gated Win32 `wlanapi.dll` / `iphlpapi.dll` mutation helpers, sliced ACM/DHCP poll
//! helpers, and live `WindowsScanOps` / `WindowsConnectOps` adapters used by
//! [`crate::wifi::windows`].

#![cfg(windows)]

use crate::{
    agent_warn,
    state::unix_now,
    wifi::{
        UplinkHint, WifiError, WifiLease, WifiResult,
        permit::WifiWritePermit,
        windows_connect_flow::{WindowsConnectOps, WindowsDhcpPollResult, WindowsScanOps},
        windows_ip::{
            WindowsDnsSnapshot, WindowsIpInterfaceSnapshot, WindowsNicRestoreEntry,
            WindowsNicRestoreStore,
            guard::{UplinkProtectionSnapshot, WindowsRestoreOpOutcome},
            isolated_dns_target, isolated_ip_interface_target, select_best_dhcp_ipv4,
        },
        windows_ip_native::{
            apply_dns_settings, apply_ip_interface_settings, delete_default_routes_for_interface,
            get_dns_settings_snapshot, get_ip_interface_snapshot, is_interface_missing_error,
            query_adapter_ip_snapshots, snapshot_uplink_protection,
        },
        windows_profile::{
            RawGuid, WlanErrorOp, format_guid, is_wlan_auth_failure_reason, map_win32_wlan_error,
            map_wlan_reason_code,
        },
        windows_wlan_native::{
            WlanAcmEvent, WlanHandle, WlanNotificationGuard, ZeroizingWideBuf, make_dot11_ssid,
            query_interface_state_raw, read_scanned_aps, wlan_reason_code_to_string,
        },
    },
};
use lp_agent_proto::ScannedWifiAp;
use std::{
    cell::RefCell,
    mem::size_of,
    ptr::{null, null_mut},
    sync::mpsc,
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_NOT_FOUND, ERROR_SUCCESS},
        NetworkManagement::{
            Ndis::{NDIS_OBJECT_HEADER, NDIS_OBJECT_TYPE_DEFAULT},
            WiFi::{
                DOT11_BSSID_LIST, DOT11_BSSID_LIST_REVISION_1, WLAN_CONNECTION_PARAMETERS,
                WLAN_REASON_CODE_SUCCESS, WlanConnect, WlanDisconnect, WlanScan, WlanSetInterface,
                dot11_BSS_type_infrastructure, wlan_connection_mode_temporary_profile,
                wlan_interface_state_connected, wlan_intf_opcode_background_scan_enabled,
            },
        },
    },
    core::GUID,
};

/// Stateful per-slice ACM association waiter driven by [`crate::wifi::windows_connect_flow`].
pub(crate) struct AcmWaitTracker {
    saw_start: bool,
    last_attempt_fail: Option<u32>,
}

impl AcmWaitTracker {
    pub(crate) fn new() -> Self {
        Self {
            saw_start: false,
            last_attempt_fail: None,
        }
    }

    pub(crate) fn poll_slice(
        &mut self,
        rx: &mpsc::Receiver<WlanAcmEvent>,
        target_ssid: &str,
        slice: Duration,
    ) -> WifiResult<Option<()>> {
        match rx.recv_timeout(slice) {
            Ok(WlanAcmEvent::ConnectionStart { ssid }) => {
                if ssid.is_empty() || ssid == target_ssid {
                    self.saw_start = true;
                }
                Ok(None)
            }
            Ok(WlanAcmEvent::ConnectionComplete { ssid, reason_code }) => {
                if !ssid.is_empty() && ssid != target_ssid {
                    return Ok(None);
                }
                if reason_code == WLAN_REASON_CODE_SUCCESS {
                    return Ok(Some(()));
                }
                let effective_reason = match self.last_attempt_fail {
                    Some(prev)
                        if is_wlan_auth_failure_reason(prev)
                            && !is_wlan_auth_failure_reason(reason_code) =>
                    {
                        prev
                    }
                    _ => reason_code,
                };
                let desc = wlan_reason_code_to_string(effective_reason);
                Err(map_wlan_reason_code(
                    effective_reason,
                    target_ssid,
                    desc.as_deref(),
                ))
            }
            Ok(WlanAcmEvent::ConnectionAttemptFail { ssid, reason_code }) => {
                if !ssid.is_empty() && ssid != target_ssid {
                    return Ok(None);
                }
                if is_wlan_auth_failure_reason(reason_code) {
                    let desc = wlan_reason_code_to_string(reason_code);
                    return Err(map_wlan_reason_code(
                        reason_code,
                        target_ssid,
                        desc.as_deref(),
                    ));
                }
                self.last_attempt_fail = Some(reason_code);
                Ok(None)
            }
            Ok(WlanAcmEvent::Disconnected { ssid, reason_code }) => {
                if self.saw_start && (ssid.is_empty() || ssid == target_ssid) {
                    let effective = self.last_attempt_fail.unwrap_or(reason_code);
                    let desc = wlan_reason_code_to_string(effective);
                    return Err(map_wlan_reason_code(
                        effective,
                        target_ssid,
                        desc.as_deref(),
                    ));
                }
                Ok(None)
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(WifiError::Io("无线通知通道意外中断".into()))
            }
        }
    }

    pub(crate) fn timeout_error(&self, target_ssid: &str) -> WifiError {
        if let Some(reason) = self.last_attempt_fail {
            let desc = wlan_reason_code_to_string(reason);
            return map_wlan_reason_code(reason, target_ssid, desc.as_deref());
        }
        WifiError::Timeout(format!("等待无线网络 {target_ssid} 关联通知超时"))
    }
}

pub(crate) fn poll_dhcp_lease_once(
    handle: &WlanHandle,
    raw_guid: RawGuid,
    canonical: &str,
    if_index: u32,
    friendly_name: &str,
    ssid: &str,
    bssid: Option<String>,
) -> WifiResult<Option<WindowsDhcpPollResult>> {
    let guid: GUID = raw_guid.into();
    if let Some(state) = query_interface_state_raw(handle, &guid)
        && state != wlan_interface_state_connected
    {
        return Err(WifiError::Disconnected(format!(
            "关联 {ssid} 后在等待 DHCP 期间断开（可能受系统策略或设备单连接限制）"
        )));
    }

    let adapters = query_adapter_ip_snapshots()?;
    let Some(adapter) = adapters
        .iter()
        .find(|a| a.nic_id.eq_ignore_ascii_case(canonical))
    else {
        return Ok(None);
    };
    let Some(cidr) = select_best_dhcp_ipv4(&adapter.ipv4_addrs) else {
        return Ok(None);
    };

    Ok(Some(WindowsDhcpPollResult {
        lease: WifiLease {
            nic_id: canonical.to_owned(),
            interface_name: (!friendly_name.is_empty()).then(|| friendly_name.to_owned()),
            if_index: Some(if_index),
            ssid: ssid.to_owned(),
            bssid,
            local_ip: cidr.addr,
            prefix_len: cidr.prefix_len,
            dhcp_server_ip: adapter.dhcp_server_ip,
            gateway_ip: adapter.gateway_ips.first().copied(),
            mock_endpoints: None,
        },
        has_dns_servers: !adapter.dns_servers_v4.is_empty(),
    }))
}

pub(crate) fn wlan_disconnect(
    handle: &WlanHandle,
    raw_guid: RawGuid,
    nic_id: &str,
    permit: &dyn WifiWritePermit,
) -> WifiResult<()> {
    permit.check()?;
    let guid: GUID = raw_guid.into();
    let rc = unsafe { WlanDisconnect(handle.0, &guid, null()) };
    if rc == ERROR_SUCCESS || rc == ERROR_NOT_FOUND {
        return Ok(());
    }
    agent_warn!(
        "wifi",
        "调用 WlanDisconnect 返回非零错误码 nic={nic_id} code={rc}"
    );
    Err(map_win32_wlan_error(rc, WlanErrorOp::Disconnect, nic_id))
}

pub(crate) fn disable_background_scan_guarded(
    handle: &WlanHandle,
    raw_guid: RawGuid,
    nic_id: &str,
    permit: &dyn WifiWritePermit,
) -> WifiResult<()> {
    permit.check()?;
    let guid: GUID = raw_guid.into();
    let disable_bg: i32 = 0;
    let rc = unsafe {
        WlanSetInterface(
            handle.0,
            &guid,
            wlan_intf_opcode_background_scan_enabled,
            size_of::<i32>() as u32,
            (&raw const disable_bg).cast(),
            null(),
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(WifiError::Io(format!(
            "禁用副网卡后台扫描失败 nic={nic_id} code={rc}"
        )));
    }
    Ok(())
}

pub(crate) fn restore_ip_setting(
    if_index: u32,
    nic_id: &str,
    settings: &WindowsIpInterfaceSnapshot,
    permit: &dyn WifiWritePermit,
) -> WindowsRestoreOpOutcome {
    if let Err(err) = permit.check() {
        return WindowsRestoreOpOutcome::Failed(err);
    }
    match apply_ip_interface_settings(if_index, settings, permit) {
        Ok(()) => WindowsRestoreOpOutcome::Applied,
        Err(err) if is_interface_missing_error(&err) => {
            agent_warn!("wifi", "恢复阶段未找到网卡，跳过 IP 还原 nic={nic_id}");
            WindowsRestoreOpOutcome::MissingInterface
        }
        Err(err) => {
            agent_warn!(
                "wifi",
                "恢复副网卡 IP 接口属性失败 nic={nic_id} reason={err}"
            );
            WindowsRestoreOpOutcome::Failed(err)
        }
    }
}

pub(crate) fn restore_dns_setting(
    raw_guid: RawGuid,
    nic_id: &str,
    settings: &WindowsDnsSnapshot,
    permit: &dyn WifiWritePermit,
) -> WindowsRestoreOpOutcome {
    if let Err(err) = permit.check() {
        return WindowsRestoreOpOutcome::Failed(err);
    }
    match apply_dns_settings(raw_guid, settings, permit) {
        Ok(()) => WindowsRestoreOpOutcome::Applied,
        Err(err) if is_interface_missing_error(&err) => {
            agent_warn!("wifi", "恢复阶段未找到网卡，跳过 DNS 还原 nic={nic_id}");
            WindowsRestoreOpOutcome::MissingInterface
        }
        Err(err) => {
            agent_warn!("wifi", "恢复副网卡 DNS 设置失败 nic={nic_id} reason={err}");
            WindowsRestoreOpOutcome::Failed(err)
        }
    }
}

pub(crate) struct LiveScanOps<'a> {
    pub raw_guid: RawGuid,
    pub handle: &'a WlanHandle,
    pub rx: RefCell<Option<(WlanNotificationGuard<'a>, mpsc::Receiver<WlanAcmEvent>)>>,
}

impl WindowsScanOps for LiveScanOps<'_> {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        snapshot_uplink_protection(hint)
    }

    fn issue_wlan_scan(&self, canonical: &str, permit: &dyn WifiWritePermit) -> WifiResult<()> {
        permit.check()?;
        let (guard, rx) = WlanNotificationGuard::register(self.handle, self.raw_guid)?;
        *self.rx.borrow_mut() = Some((guard, rx));
        permit.check()?;
        let guid: GUID = self.raw_guid.into();
        let scan_rc = unsafe { WlanScan(self.handle.0, &guid, null(), null(), null()) };
        if scan_rc != ERROR_SUCCESS {
            return Err(map_win32_wlan_error(scan_rc, WlanErrorOp::Scan, canonical));
        }
        Ok(())
    }

    fn poll_scan_slice(&self, slice: Duration) -> WifiResult<Option<()>> {
        let borrow = self.rx.borrow();
        let Some((_, rx)) = borrow.as_ref() else {
            return Ok(Some(()));
        };
        match rx.recv_timeout(slice) {
            Ok(WlanAcmEvent::ScanComplete) => Ok(Some(())),
            Ok(WlanAcmEvent::ScanFail(reason)) => {
                let desc = wlan_reason_code_to_string(reason);
                Err(map_wlan_reason_code(
                    reason,
                    &format_guid(self.raw_guid),
                    desc.as_deref(),
                ))
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(Some(())),
        }
    }

    fn read_scanned_aps(&self, canonical: &str) -> WifiResult<Vec<ScannedWifiAp>> {
        *self.rx.borrow_mut() = None;
        read_scanned_aps(self.handle, self.raw_guid, canonical)
    }
}

pub(crate) struct LiveConnectOps<'a> {
    pub raw_guid: RawGuid,
    pub ssid: &'a str,
    pub profile_name: &'a str,
    pub desired_bssid: Option<String>,
    pub profile_wide: &'a ZeroizingWideBuf,
    pub restore_store: WindowsNicRestoreStore,
    pub handle: &'a WlanHandle,
    pub notif: RefCell<Option<(WlanNotificationGuard<'a>, mpsc::Receiver<WlanAcmEvent>)>>,
    pub acm_tracker: RefCell<AcmWaitTracker>,
}

impl WindowsConnectOps for LiveConnectOps<'_> {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        snapshot_uplink_protection(hint)
    }

    fn capture_baseline_and_record(&self, canonical: &str, if_index: u32) -> WifiResult<bool> {
        let orig_ip = get_ip_interface_snapshot(if_index)?;
        let orig_dns = get_dns_settings_snapshot(self.raw_guid)?;
        let inserted = self
            .restore_store
            .record_if_absent(WindowsNicRestoreEntry {
                nic_id: canonical.to_owned(),
                if_index: Some(if_index),
                ip_interface: orig_ip,
                dns: Some(orig_dns),
                profile_name: Some(self.profile_name.to_owned()),
                ssid: Some(self.ssid.to_owned()),
                bssid: self.desired_bssid.clone(),
                restore_state:
                    crate::wifi::windows_ip::WindowsRestoreEntryState::ActiveAgentAssociation,
                captured_at: unix_now(),
            })
            .map_err(|err| WifiError::Io(format!("写入无线网卡恢复快照失败：{err}")))?;
        if !inserted {
            self.restore_store
                .update_association_metadata(
                    canonical,
                    Some(self.profile_name.to_owned()),
                    Some(self.ssid.to_owned()),
                    self.desired_bssid.clone(),
                )
                .map_err(|err| WifiError::Io(format!("更新无线网卡关联元数据失败：{err}")))?;
        }
        Ok(true)
    }

    fn apply_ip_isolation(&self, if_index: u32, permit: &dyn WifiWritePermit) -> WifiResult<()> {
        apply_ip_interface_settings(if_index, &isolated_ip_interface_target(), permit)
    }

    fn apply_dns_isolation(
        &self,
        _canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        apply_dns_settings(self.raw_guid, &isolated_dns_target(), permit)
    }

    fn wlan_connect(
        &self,
        _canonical: &str,
        ssid: &str,
        desired_bssid: Option<[u8; 6]>,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        permit.check()?;
        let (notif_guard, rx) = WlanNotificationGuard::register(self.handle, self.raw_guid)?;
        let guid: GUID = self.raw_guid.into();
        let mut dot11_ssid = make_dot11_ssid(ssid)?;
        let mut bssid_list = desired_bssid.map(|mac| DOT11_BSSID_LIST {
            Header: NDIS_OBJECT_HEADER {
                Type: NDIS_OBJECT_TYPE_DEFAULT as u8,
                Revision: DOT11_BSSID_LIST_REVISION_1 as u8,
                Size: size_of::<DOT11_BSSID_LIST>() as u16,
            },
            uNumOfEntries: 1,
            uTotalNumOfEntries: 1,
            BSSIDs: mac,
        });
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_temporary_profile,
            strProfile: self.profile_wide.as_ptr(),
            pDot11Ssid: &mut dot11_ssid,
            pDesiredBssidList: bssid_list
                .as_mut()
                .map_or(null_mut(), |list| list as *mut DOT11_BSSID_LIST),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };

        permit.check()?;
        let conn_rc = unsafe { WlanConnect(self.handle.0, &guid, &params, null()) };
        if conn_rc != ERROR_SUCCESS {
            return Err(map_win32_wlan_error(conn_rc, WlanErrorOp::Connect, ssid));
        }
        *self.notif.borrow_mut() = Some((notif_guard, rx));
        Ok(())
    }

    fn poll_acm_slice(&self, slice: Duration) -> WifiResult<Option<()>> {
        let borrow = self.notif.borrow();
        let Some((_, rx)) = borrow.as_ref() else {
            return Err(WifiError::Io("无线通知通道未初始化".into()));
        };
        let done = self
            .acm_tracker
            .borrow_mut()
            .poll_slice(rx, self.ssid, slice)?;
        if done.is_some() {
            drop(borrow);
            *self.notif.borrow_mut() = None;
        }
        Ok(done)
    }

    fn acm_timeout_error(&self, ssid: &str) -> WifiError {
        self.acm_tracker.borrow().timeout_error(ssid)
    }

    fn disable_background_scan(
        &self,
        canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        disable_background_scan_guarded(self.handle, self.raw_guid, canonical, permit)
    }

    fn poll_dhcp_lease(
        &self,
        canonical: &str,
        if_index: u32,
        friendly_name: &str,
        ssid: &str,
        bssid: Option<String>,
    ) -> WifiResult<Option<WindowsDhcpPollResult>> {
        poll_dhcp_lease_once(
            self.handle,
            self.raw_guid,
            canonical,
            if_index,
            friendly_name,
            ssid,
            bssid,
        )
    }

    fn delete_default_routes(
        &self,
        if_index: u32,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<usize> {
        delete_default_routes_for_interface(if_index, permit)
    }

    fn reapply_dns_after_dhcp(
        &self,
        canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        apply_dns_settings(self.raw_guid, &isolated_dns_target(), permit)?;
        if let Ok(rechecked) = query_adapter_ip_snapshots()
            && let Some(after) = rechecked
                .iter()
                .find(|a| a.nic_id.eq_ignore_ascii_case(canonical))
            && !after.dns_servers_v4.is_empty()
        {
            agent_warn!(
                "wifi",
                "副网卡仍保留 DHCP 下发 DNS，已依赖高跃点与禁默认路由隔离 nic={} dns={:?}",
                canonical,
                after.dns_servers_v4
            );
        }
        Ok(())
    }

    fn sleep_slice(&self, slice: Duration) {
        std::thread::sleep(slice);
    }
}
