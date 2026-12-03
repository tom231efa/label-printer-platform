//! Low-level Win32 `wlanapi.dll` RAII wrappers, ACM-only notification callback guard, interface
//! queries, scan list readers, association wait loop, and post-DHCP isolation enforcement.

#![cfg(windows)]

use crate::wifi::{
    WifiError, WifiResult,
    windows_ip::guard::WindowsLiveAssociation,
    windows_profile::{
        RawGuid, WlanErrorOp, format_bssid, map_dot11_security, map_win32_wlan_error,
    },
};
use lp_agent_proto::{ScannedWifiAp, WifiSecurityKind};
use std::{
    collections::HashMap,
    ptr::{null, null_mut},
    sync::{
        atomic::{Ordering, compiler_fence},
        mpsc,
    },
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_INVALID_STATE, ERROR_NOT_FOUND, ERROR_SUCCESS, HANDLE},
        NetworkManagement::WiFi::{
            DOT11_SSID, L2_NOTIFICATION_DATA, WLAN_AVAILABLE_NETWORK_LIST, WLAN_BSS_LIST,
            WLAN_CONNECTION_ATTRIBUTES, WLAN_CONNECTION_NOTIFICATION_DATA,
            WLAN_INTERFACE_INFO_LIST, WLAN_INTERFACE_STATE, WLAN_NOTIFICATION_SOURCE_ACM,
            WLAN_NOTIFICATION_SOURCE_NONE, WLAN_RADIO_STATE, WlanCloseHandle, WlanEnumInterfaces,
            WlanFreeMemory, WlanGetAvailableNetworkList, WlanGetNetworkBssList, WlanOpenHandle,
            WlanQueryInterface, WlanReasonCodeToString, WlanRegisterNotification,
            dot11_BSS_type_infrastructure, dot11_radio_state_off,
            wlan_connection_mode_temporary_profile, wlan_interface_state_disconnected,
            wlan_interface_state_disconnecting, wlan_interface_state_not_ready,
            wlan_intf_opcode_current_connection, wlan_intf_opcode_interface_state,
            wlan_intf_opcode_radio_state, wlan_notification_acm_connection_attempt_fail,
            wlan_notification_acm_connection_complete, wlan_notification_acm_connection_start,
            wlan_notification_acm_disconnected, wlan_notification_acm_scan_complete,
            wlan_notification_acm_scan_fail,
        },
    },
    core::GUID,
};

pub(crate) struct WlanHandle(pub(crate) HANDLE);

// SAFETY: A Win32 WLAN client handle from `WlanOpenHandle` is process-scoped and safe to transfer
// across threads while owned exclusively by one holder or guarded by a mutex.
unsafe impl Send for WlanHandle {}

impl WlanHandle {
    pub(crate) fn open() -> WifiResult<Self> {
        let mut negotiated: u32 = 0;
        let mut handle: HANDLE = null_mut();
        let rc = unsafe { WlanOpenHandle(2, null(), &mut negotiated, &mut handle) };
        if rc != ERROR_SUCCESS || handle.is_null() {
            return Err(map_win32_wlan_error(
                rc,
                WlanErrorOp::OpenHandle,
                "WlanOpenHandle",
            ));
        }
        Ok(Self(handle))
    }
}

impl Drop for WlanHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WlanCloseHandle(self.0, null());
            }
            self.0 = null_mut();
        }
    }
}

pub(crate) struct WlanMemGuard(pub(crate) *const core::ffi::c_void);

impl Drop for WlanMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WlanFreeMemory(self.0);
            }
        }
    }
}

/// NUL-terminated UTF-16 buffer that scrubs its backing memory with volatile writes on drop.
pub(crate) struct ZeroizingWideBuf(Vec<u16>);

impl ZeroizingWideBuf {
    pub(crate) fn from_str(s: &str) -> Self {
        Self(s.encode_utf16().chain(std::iter::once(0)).collect())
    }

    pub(crate) fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }
}

impl Drop for ZeroizingWideBuf {
    fn drop(&mut self) {
        for word in &mut self.0 {
            // SAFETY: `word` is a valid mutable reference to an initialized `u16`.
            unsafe {
                std::ptr::write_volatile(word, 0);
            }
        }
        compiler_fence(Ordering::SeqCst);
    }
}

#[derive(Debug, Clone)]
pub(crate) enum WlanAcmEvent {
    ScanComplete,
    ScanFail(u32),
    ConnectionStart { ssid: String },
    ConnectionComplete { ssid: String, reason_code: u32 },
    ConnectionAttemptFail { ssid: String, reason_code: u32 },
    Disconnected { ssid: String, reason_code: u32 },
}

struct WlanCallbackCtx {
    target_guid: RawGuid,
    tx: mpsc::Sender<WlanAcmEvent>,
}

/// RAII ACM-only notification registration guard.
///
/// Unregisters with `WLAN_NOTIFICATION_SOURCE_NONE` before dropping `ctx_ptr`, which Windows
/// guarantees waits for any in-flight callback to finish without holding any caller mutex.
pub(crate) struct WlanNotificationGuard<'a> {
    handle: &'a WlanHandle,
    ctx_ptr: *mut WlanCallbackCtx,
}

impl<'a> WlanNotificationGuard<'a> {
    pub(crate) fn register(
        handle: &'a WlanHandle,
        target_guid: RawGuid,
    ) -> WifiResult<(Self, mpsc::Receiver<WlanAcmEvent>)> {
        let (tx, rx) = mpsc::channel();
        let ctx_ptr = Box::into_raw(Box::new(WlanCallbackCtx { target_guid, tx }));
        let rc = unsafe {
            WlanRegisterNotification(
                handle.0,
                WLAN_NOTIFICATION_SOURCE_ACM,
                0,
                Some(acm_notification_callback),
                ctx_ptr.cast(),
                null(),
                null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            // SAFETY: Registration failed, so no callback can ever reference `ctx_ptr`.
            unsafe {
                drop(Box::from_raw(ctx_ptr));
            }
            return Err(map_win32_wlan_error(
                rc,
                WlanErrorOp::RegisterNotification,
                "WlanRegisterNotification(ACM)",
            ));
        }
        Ok((Self { handle, ctx_ptr }, rx))
    }
}

impl Drop for WlanNotificationGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: `WlanRegisterNotification(NONE)` blocks until any running callback completes.
        unsafe {
            let _ = WlanRegisterNotification(
                self.handle.0,
                WLAN_NOTIFICATION_SOURCE_NONE,
                0,
                None,
                null(),
                null(),
                null_mut(),
            );
            drop(Box::from_raw(self.ctx_ptr));
        }
    }
}

unsafe extern "system" fn acm_notification_callback(
    data: *mut L2_NOTIFICATION_DATA,
    context: *mut core::ffi::c_void,
) {
    if data.is_null() || context.is_null() {
        return;
    }
    // SAFETY: Windows supplies valid pointers for the duration of the callback invocation.
    let notif = unsafe { &*data };
    let ctx = unsafe { &*context.cast::<WlanCallbackCtx>() };
    if notif.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM
        || RawGuid::from(notif.InterfaceGuid) != ctx.target_guid
    {
        return;
    }

    let code = notif.NotificationCode as i32;
    let event = match code {
        c if c == wlan_notification_acm_scan_complete => Some(WlanAcmEvent::ScanComplete),
        c if c == wlan_notification_acm_scan_fail => {
            let reason =
                if !notif.pData.is_null() && (notif.dwDataSize as usize) >= size_of::<u32>() {
                    unsafe { *notif.pData.cast::<u32>() }
                } else {
                    0
                };
            Some(WlanAcmEvent::ScanFail(reason))
        }
        c if c == wlan_notification_acm_connection_start
            || c == wlan_notification_acm_connection_complete
            || c == wlan_notification_acm_connection_attempt_fail
            || c == wlan_notification_acm_disconnected =>
        {
            if notif.pData.is_null()
                || (notif.dwDataSize as usize) < size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>()
            {
                None
            } else {
                let conn = unsafe { &*notif.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>() };
                let ssid = dot11_ssid_to_string(&conn.dot11Ssid);
                let reason_code = conn.wlanReasonCode;
                if c == wlan_notification_acm_connection_start {
                    Some(WlanAcmEvent::ConnectionStart { ssid })
                } else if c == wlan_notification_acm_connection_complete {
                    Some(WlanAcmEvent::ConnectionComplete { ssid, reason_code })
                } else if c == wlan_notification_acm_connection_attempt_fail {
                    Some(WlanAcmEvent::ConnectionAttemptFail { ssid, reason_code })
                } else {
                    Some(WlanAcmEvent::Disconnected { ssid, reason_code })
                }
            }
        }
        _ => None,
    };

    if let Some(ev) = event {
        let _ = ctx.tx.send(ev);
    }
}

pub(crate) struct EnumeratedWlanIface {
    pub(crate) guid: RawGuid,
    pub(crate) description: String,
    pub(crate) state: WLAN_INTERFACE_STATE,
}

pub(crate) fn enum_wlan_interfaces(handle: &WlanHandle) -> WifiResult<Vec<EnumeratedWlanIface>> {
    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = null_mut();
    let rc = unsafe { WlanEnumInterfaces(handle.0, null(), &mut list_ptr) };
    if rc != ERROR_SUCCESS || list_ptr.is_null() {
        return Err(map_win32_wlan_error(
            rc,
            WlanErrorOp::EnumInterfaces,
            "WlanEnumInterfaces",
        ));
    }
    let _guard = WlanMemGuard(list_ptr.cast());
    let items = unsafe {
        let count = (*list_ptr).dwNumberOfItems as usize;
        std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count)
    };
    let mut out = Vec::with_capacity(items.len());
    for info in items {
        let nul = info
            .strInterfaceDescription
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.strInterfaceDescription.len());
        let description = String::from_utf16_lossy(&info.strInterfaceDescription[..nul]);
        out.push(EnumeratedWlanIface {
            guid: RawGuid::from(info.InterfaceGuid),
            description,
            state: info.isState,
        });
    }
    Ok(out)
}

pub(crate) fn query_radio_powered(
    handle: &WlanHandle,
    raw_guid: RawGuid,
    iface_state: WLAN_INTERFACE_STATE,
) -> bool {
    let guid: GUID = raw_guid.into();
    let mut size: u32 = 0;
    let mut ptr: *mut core::ffi::c_void = null_mut();
    let rc = unsafe {
        WlanQueryInterface(
            handle.0,
            &guid,
            wlan_intf_opcode_radio_state,
            null(),
            &mut size,
            &mut ptr,
            null_mut(),
        )
    };
    if rc != ERROR_SUCCESS || ptr.is_null() || (size as usize) < size_of::<WLAN_RADIO_STATE>() {
        return iface_state != wlan_interface_state_not_ready;
    }
    let _guard = WlanMemGuard(ptr);
    let radio = unsafe { &*ptr.cast::<WLAN_RADIO_STATE>() };
    let phys = (radio.dwNumberOfPhys as usize).min(radio.PhyRadioState.len());
    if phys == 0 {
        return iface_state != wlan_interface_state_not_ready;
    }
    radio.PhyRadioState[..phys].iter().any(|p| {
        p.dot11SoftwareRadioState != dot11_radio_state_off
            && p.dot11HardwareRadioState != dot11_radio_state_off
    })
}

pub(crate) fn query_interface_state_raw(
    handle: &WlanHandle,
    guid: &GUID,
) -> Option<WLAN_INTERFACE_STATE> {
    let mut size: u32 = 0;
    let mut ptr: *mut core::ffi::c_void = null_mut();
    let rc = unsafe {
        WlanQueryInterface(
            handle.0,
            guid,
            wlan_intf_opcode_interface_state,
            null(),
            &mut size,
            &mut ptr,
            null_mut(),
        )
    };
    if rc != ERROR_SUCCESS || ptr.is_null() || (size as usize) < size_of::<WLAN_INTERFACE_STATE>() {
        return None;
    }
    let _guard = WlanMemGuard(ptr);
    Some(unsafe { *ptr.cast::<WLAN_INTERFACE_STATE>() })
}

/// Queries the live OS 802.11 association on `raw_guid` via `WlanQueryInterface`.
///
/// Checks `wlan_intf_opcode_interface_state` first (which does not require Win11 24H2 location
/// consent) so disconnected/not-ready NICs return [`WindowsLiveAssociation::Disconnected`] even
/// when location permission is off. When connected or associating, queries
/// `wlan_intf_opcode_current_connection` to obtain the authoritative live connection mode,
/// temporary profile name, SSID, and BSSID; if that query fails (for example `ERROR_ACCESS_DENIED`
/// while connected), returns [`WindowsLiveAssociation::Unverifiable`] so callers fail closed.
pub(crate) fn query_current_association(
    handle: &WlanHandle,
    raw_guid: RawGuid,
    canonical: &str,
) -> WindowsLiveAssociation {
    let guid: GUID = raw_guid.into();
    if let Some(state) = query_interface_state_raw(handle, &guid)
        && matches!(
            state,
            s if s == wlan_interface_state_disconnected
                || s == wlan_interface_state_not_ready
                || s == wlan_interface_state_disconnecting
        )
    {
        return WindowsLiveAssociation::Disconnected;
    }

    let mut size: u32 = 0;
    let mut ptr: *mut core::ffi::c_void = null_mut();
    let rc = unsafe {
        WlanQueryInterface(
            handle.0,
            &guid,
            wlan_intf_opcode_current_connection,
            null(),
            &mut size,
            &mut ptr,
            null_mut(),
        )
    };
    if rc == ERROR_INVALID_STATE || rc == ERROR_NOT_FOUND {
        return WindowsLiveAssociation::Disconnected;
    }
    if rc != ERROR_SUCCESS
        || ptr.is_null()
        || (size as usize) < size_of::<WLAN_CONNECTION_ATTRIBUTES>()
    {
        return WindowsLiveAssociation::Unverifiable(format!(
            "WlanQueryInterface(current_connection) failed on {canonical} (code={rc}, size={size})"
        ));
    }
    let _guard = WlanMemGuard(ptr);
    let attrs = unsafe { &*ptr.cast::<WLAN_CONNECTION_ATTRIBUTES>() };
    if matches!(
        attrs.isState,
        s if s == wlan_interface_state_disconnected
            || s == wlan_interface_state_not_ready
            || s == wlan_interface_state_disconnecting
    ) {
        return WindowsLiveAssociation::Disconnected;
    }
    let nul = attrs
        .strProfileName
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(attrs.strProfileName.len());
    let profile_name = String::from_utf16_lossy(&attrs.strProfileName[..nul]);
    let ssid = dot11_ssid_to_string(&attrs.wlanAssociationAttributes.dot11Ssid);
    let raw_bssid = attrs.wlanAssociationAttributes.dot11Bssid;
    let bssid = raw_bssid
        .iter()
        .any(|&b| b != 0)
        .then(|| format_bssid(raw_bssid));
    WindowsLiveAssociation::Associated {
        is_temporary_profile: attrs.wlanConnectionMode == wlan_connection_mode_temporary_profile,
        profile_name,
        ssid,
        bssid,
    }
}

pub(crate) fn read_scanned_aps(
    handle: &WlanHandle,
    raw_guid: RawGuid,
    canonical: &str,
) -> WifiResult<Vec<ScannedWifiAp>> {
    let guid: GUID = raw_guid.into();
    let mut avail_ptr: *mut WLAN_AVAILABLE_NETWORK_LIST = null_mut();
    let rc_avail =
        unsafe { WlanGetAvailableNetworkList(handle.0, &guid, 0, null(), &mut avail_ptr) };
    if rc_avail != ERROR_SUCCESS {
        return Err(map_win32_wlan_error(
            rc_avail,
            WlanErrorOp::GetAvailableNetworks,
            canonical,
        ));
    }
    let _avail_guard = WlanMemGuard(avail_ptr.cast());

    let mut security_by_ssid: HashMap<String, (WifiSecurityKind, u8)> = HashMap::new();
    if !avail_ptr.is_null() {
        let nets = unsafe {
            let count = (*avail_ptr).dwNumberOfItems as usize;
            std::slice::from_raw_parts((*avail_ptr).Network.as_ptr(), count)
        };
        for net in nets {
            if net.dot11BssType != dot11_BSS_type_infrastructure {
                continue;
            }
            let ssid = dot11_ssid_to_string(&net.dot11Ssid);
            if ssid.is_empty() {
                continue;
            }
            let sec = map_dot11_security(net.bSecurityEnabled != 0, net.dot11DefaultAuthAlgorithm);
            let sig = net.wlanSignalQuality.min(100) as u8;
            security_by_ssid
                .entry(ssid)
                .and_modify(|(existing_sec, existing_sig)| {
                    if sig > *existing_sig {
                        *existing_sig = sig;
                    }
                    if *existing_sec == WifiSecurityKind::Unknown
                        && sec != WifiSecurityKind::Unknown
                    {
                        *existing_sec = sec;
                    }
                })
                .or_insert((sec, sig));
        }
    }

    let mut bss_ptr: *mut WLAN_BSS_LIST = null_mut();
    let rc_bss = unsafe {
        WlanGetNetworkBssList(
            handle.0,
            &guid,
            null(),
            dot11_BSS_type_infrastructure,
            0,
            null(),
            &mut bss_ptr,
        )
    };
    if rc_bss != ERROR_SUCCESS {
        return Err(map_win32_wlan_error(
            rc_bss,
            WlanErrorOp::GetBssList,
            canonical,
        ));
    }
    let _bss_guard = WlanMemGuard(bss_ptr.cast());

    let mut raw_bss = Vec::new();
    if !bss_ptr.is_null() {
        let entries = unsafe {
            let count = (*bss_ptr).dwNumberOfItems as usize;
            std::slice::from_raw_parts((*bss_ptr).wlanBssEntries.as_ptr(), count)
        };
        for entry in entries {
            if entry.dot11BssType != dot11_BSS_type_infrastructure {
                continue;
            }
            let ssid = dot11_ssid_to_string(&entry.dot11Ssid);
            if ssid.is_empty() {
                continue;
            }
            raw_bss.push(crate::wifi::windows_profile::WindowsRawBssEntry {
                ssid,
                bssid: format_bssid(entry.dot11Bssid),
                link_quality: entry.uLinkQuality.min(100) as u8,
            });
        }
    }
    Ok(crate::wifi::windows_profile::merge_windows_scan_lists(
        &raw_bss,
        &security_by_ssid,
    ))
}

pub(crate) fn make_dot11_ssid(ssid: &str) -> WifiResult<DOT11_SSID> {
    let bytes = ssid.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return Err(WifiError::Io(
            "无线网络名称长度无效（须为 1–32 字节）".into(),
        ));
    }
    let mut uc = [0u8; 32];
    uc[..bytes.len()].copy_from_slice(bytes);
    Ok(DOT11_SSID {
        uSSIDLength: bytes.len() as u32,
        ucSSID: uc,
    })
}

pub(crate) fn dot11_ssid_to_string(ssid: &DOT11_SSID) -> String {
    let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
    String::from_utf8_lossy(&ssid.ucSSID[..len]).into_owned()
}

pub(crate) fn wlan_reason_code_to_string(reason_code: u32) -> Option<String> {
    let mut buf = [0u16; 256];
    // SAFETY: `windows-sys 0.61.2` types `pstringbuffer` as `PCWSTR` (`*const u16`) even though
    // `WlanReasonCodeToString` writes UTF-16 output into the buffer; obtaining the pointer via
    // `as_mut_ptr().cast_const()` preserves write provenance for the OS write.
    let rc = unsafe {
        WlanReasonCodeToString(
            reason_code,
            buf.len() as u32,
            buf.as_mut_ptr().cast_const(),
            null(),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..nul]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

pub(crate) fn probe_cached_available_network_count(
    handle: &WlanHandle,
    raw_guid: RawGuid,
    canonical: &str,
) -> WifiResult<usize> {
    let guid: GUID = raw_guid.into();
    let mut list_ptr: *mut WLAN_AVAILABLE_NETWORK_LIST = null_mut();
    let rc = unsafe { WlanGetAvailableNetworkList(handle.0, &guid, 0, null(), &mut list_ptr) };
    if rc != ERROR_SUCCESS {
        return Err(map_win32_wlan_error(
            rc,
            WlanErrorOp::GetAvailableNetworks,
            canonical,
        ));
    }
    let _guard = WlanMemGuard(list_ptr.cast());
    Ok(if list_ptr.is_null() {
        0
    } else {
        unsafe { (*list_ptr).dwNumberOfItems as usize }
    })
}
