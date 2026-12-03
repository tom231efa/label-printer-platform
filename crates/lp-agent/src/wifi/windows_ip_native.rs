//! Native Windows `iphlpapi.dll` and read-only Registry calls supporting secondary-NIC route/DNS
//! isolation, DHCP lease inspection, and location consent diagnostics.

#![cfg(windows)]

use crate::wifi::{
    UplinkHint, WifiError, WifiResult, normalize_socket_addr,
    permit::WifiWritePermit,
    windows_ip::{
        AdapterIpSnapshot, DefaultRouteEntry, DefaultRouteV6Entry, Ipv4CidrSerde,
        LocationConsentState, WindowsDnsSnapshot, WindowsIpInterfaceSnapshot,
        WindowsPeerRouteProbe, canonical_nic_key, guard::UplinkProtectionSnapshot,
    },
    windows_profile::{RawGuid, format_bssid, format_guid, normalize_guid_str},
    windows_wlan_native::{WlanHandle, enum_wlan_interfaces},
};
use std::{
    collections::HashSet,
    ffi::CStr,
    mem::{size_of, zeroed},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_BUFFER_OVERFLOW, ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND,
            NO_ERROR,
        },
        NetworkManagement::{
            IpHelper::{
                DNS_INTERFACE_SETTINGS, DNS_INTERFACE_SETTINGS_VERSION1, DNS_SETTING_DOMAIN,
                DNS_SETTING_NAMESERVER, DNS_SETTING_PROFILE_NAMESERVER,
                DNS_SETTING_REGISTER_ADAPTER_NAME, DNS_SETTING_REGISTRATION_ENABLED,
                DNS_SETTING_SEARCHLIST, DNS_SETTINGS_ENABLE_LLMNR, DNS_SETTINGS_QUERY_ADAPTER_NAME,
                DeleteIpForwardEntry2, FreeInterfaceDnsSettings, FreeMibTable,
                GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_INCLUDE_PREFIX, GetAdaptersAddresses,
                GetBestRoute2, GetIfEntry2, GetInterfaceDnsSettings, GetIpForwardTable2,
                GetIpInterfaceEntry, IP_ADAPTER_ADDRESSES_LH, InitializeIpInterfaceEntry,
                MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_ROW,
                SetInterfaceDnsSettings, SetIpInterfaceEntry,
            },
            Ndis::{IfOperStatusUp, MediaConnectStateConnected},
        },
        Networking::WinSock::{
            AF_INET, AF_INET6, AF_UNSPEC, IN_ADDR, IN_ADDR_0, IN_ADDR_0_0, IN6_ADDR, IN6_ADDR_0,
            IpDadStatePreferred, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_IN6_0, SOCKADDR_INET,
            SOCKET_ADDRESS,
        },
        System::Registry::{
            HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegOpenKeyExW,
            RegQueryValueExW,
        },
    },
    core::GUID,
};

struct MibTableGuard(*mut core::ffi::c_void);

impl Drop for MibTableGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeMibTable(self.0);
            }
        }
    }
}

struct DnsSettingsGuard<'a>(&'a mut DNS_INTERFACE_SETTINGS);

impl Drop for DnsSettingsGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            FreeInterfaceDnsSettings(self.0);
        }
    }
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

/// Enumerates all IPv4/IPv6 network adapters via `GetAdaptersAddresses(AF_UNSPEC)`.
pub fn query_adapter_ip_snapshots() -> WifiResult<Vec<AdapterIpSnapshot>> {
    let flags = GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS;
    let mut buf_len: u32 = 16 * 1024;
    let mut buf: Vec<u8> = vec![0u8; buf_len as usize];

    for _ in 0..4 {
        // SAFETY: `buf` is at least `buf_len` bytes long and properly sized for OS write.
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                null(),
                buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                &mut buf_len,
            )
        };
        if rc == NO_ERROR {
            let mut out = Vec::new();
            let mut cursor = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            while !cursor.is_null() {
                // SAFETY: `cursor` points to a valid linked-list node populated by Windows.
                let node = unsafe { &*cursor };
                out.push(parse_adapter_node(node));
                cursor = node.Next.cast_const();
            }
            return Ok(out);
        }
        if rc == ERROR_BUFFER_OVERFLOW {
            buf.resize(buf_len as usize, 0);
            continue;
        }
        return Err(WifiError::Io(format!(
            "读取 Windows 网络适配器信息失败 (GetAdaptersAddresses code={rc})"
        )));
    }
    Err(WifiError::Io(
        "读取 Windows 网络适配器信息失败：缓冲区连续溢出".into(),
    ))
}

fn parse_adapter_node(node: &IP_ADAPTER_ADDRESSES_LH) -> AdapterIpSnapshot {
    let raw_name = if node.AdapterName.is_null() {
        String::new()
    } else {
        // SAFETY: `AdapterName` is a NUL-terminated ANSI string provided by `GetAdaptersAddresses`.
        unsafe { CStr::from_ptr(node.AdapterName.cast()) }
            .to_string_lossy()
            .into_owned()
    };
    let nic_id = normalize_guid_str(&raw_name).unwrap_or_else(|| raw_name.to_ascii_uppercase());
    let friendly_name = read_pwstr(node.FriendlyName);
    let description = read_pwstr(node.Description);
    // SAFETY: `Anonymous1.Anonymous` is the documented `(Length, IfIndex)` view of the union.
    let if_index = unsafe { node.Anonymous1.Anonymous.IfIndex };
    let mac_address = if node.PhysicalAddressLength == 6 {
        let mut mac = [0u8; 6];
        mac.copy_from_slice(&node.PhysicalAddress[..6]);
        Some(format_bssid(mac))
    } else {
        None
    };

    let mut preferred_v4 = Vec::new();
    let mut other_v4 = Vec::new();
    let mut ipv6_addrs = Vec::new();
    let mut ucur = node.FirstUnicastAddress;
    while !ucur.is_null() {
        // SAFETY: Linked-list pointer owned by the `GetAdaptersAddresses` buffer.
        let entry = unsafe { &*ucur };
        if let Some(ip) = extract_ipv4(&entry.Address) {
            let cidr = Ipv4CidrSerde {
                addr: ip,
                prefix_len: entry.OnLinkPrefixLength,
            };
            if entry.DadState == IpDadStatePreferred {
                preferred_v4.push(cidr);
            } else {
                other_v4.push(cidr);
            }
        } else if let Some(ip6) = extract_ipv6(&entry.Address)
            && !ip6.is_unspecified()
            && !ipv6_addrs.contains(&ip6)
        {
            ipv6_addrs.push(ip6);
        }
        ucur = entry.Next;
    }
    preferred_v4.extend(other_v4);

    let dhcp_server_ip = extract_ipv4(&node.Dhcpv4Server).filter(|ip| !ip.is_unspecified());

    let mut gateway_ips = Vec::new();
    let mut gcur = node.FirstGatewayAddress;
    while !gcur.is_null() {
        // SAFETY: Linked-list pointer owned by the `GetAdaptersAddresses` buffer.
        let entry = unsafe { &*gcur };
        if let Some(ip) = extract_ipv4(&entry.Address)
            && !ip.is_unspecified()
            && !gateway_ips.contains(&ip)
        {
            gateway_ips.push(ip);
        }
        gcur = entry.Next;
    }

    let mut dns_servers_v4 = Vec::new();
    let mut dcur = node.FirstDnsServerAddress;
    while !dcur.is_null() {
        // SAFETY: Linked-list pointer owned by the `GetAdaptersAddresses` buffer.
        let entry = unsafe { &*dcur };
        if let Some(ip) = extract_ipv4(&entry.Address)
            && !ip.is_unspecified()
            && !dns_servers_v4.contains(&ip)
        {
            dns_servers_v4.push(ip);
        }
        dcur = entry.Next;
    }

    // Read-only `GetIfEntry2` query via `node.Luid` to obtain NDIS hardware-interface proof.
    let mut snap = AdapterIpSnapshot {
        nic_id,
        friendly_name,
        description,
        if_index,
        ipv6_if_index: node.Ipv6IfIndex,
        if_type: node.IfType,
        oper_up: node.OperStatus == IfOperStatusUp,
        mac_address,
        ipv4_addrs: preferred_v4,
        ipv6_addrs,
        dhcp_server_ip,
        gateway_ips,
        dns_servers_v4,
        ipv4_metric: node.Ipv4Metric,
        ipv6_metric: node.Ipv6Metric,
        ..AdapterIpSnapshot::default()
    };
    let mut if_row: MIB_IF_ROW2 = unsafe { zeroed() };
    if_row.InterfaceLuid = node.Luid;
    if unsafe { GetIfEntry2(&mut if_row) } == NO_ERROR {
        let flags = if_row.InterfaceAndOperStatusFlags._bitfield;
        snap.physical_medium = Some(if_row.PhysicalMediumType);
        snap.media_type = Some(if_row.MediaType);
        snap.hardware_interface = Some((flags & 0x01) != 0);
        snap.filter_interface = Some((flags & 0x02) != 0);
        snap.connector_present = Some((flags & 0x04) != 0);
        snap.tunnel_type = Some(if_row.TunnelType);
        snap.access_type = Some(if_row.AccessType);
        snap.media_connected = Some(if_row.MediaConnectState == MediaConnectStateConnected);
    }
    snap
}

/// Queries all active IPv4 `0.0.0.0/0` default routes via `GetIpForwardTable2(AF_INET)`.
pub fn query_default_routes_v4(
    adapters: &[AdapterIpSnapshot],
) -> WifiResult<Vec<DefaultRouteEntry>> {
    let mut table_ptr: *mut MIB_IPFORWARD_TABLE2 = null_mut();
    let rc = unsafe { GetIpForwardTable2(AF_INET, &mut table_ptr) };
    if rc == ERROR_NOT_FOUND {
        return Ok(Vec::new());
    }
    if rc != NO_ERROR || table_ptr.is_null() {
        return Err(WifiError::Io(format!(
            "读取 Windows IPv4 路由表失败 (GetIpForwardTable2 code={rc})"
        )));
    }
    let _guard = MibTableGuard(table_ptr.cast());
    // SAFETY: `table_ptr` is non-null and holds `NumEntries` contiguous `MIB_IPFORWARD_ROW2` rows.
    let rows = unsafe {
        let count = (*table_ptr).NumEntries as usize;
        std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count)
    };

    let mut out = Vec::new();
    for row in rows {
        if row.DestinationPrefix.PrefixLength != 0 {
            continue;
        }
        // SAFETY: `GetIpForwardTable2(AF_INET)` returns IPv4 rows whose `NextHop.Ipv4` is valid.
        let next_hop = unsafe {
            let b = row.NextHop.Ipv4.sin_addr.S_un.S_un_b;
            Ipv4Addr::new(b.s_b1, b.s_b2, b.s_b3, b.s_b4)
        };
        let interface_metric = adapters
            .iter()
            .find(|a| a.if_index == row.InterfaceIndex)
            .map(|a| a.ipv4_metric)
            .unwrap_or(0);
        out.push(DefaultRouteEntry {
            if_index: row.InterfaceIndex,
            next_hop,
            route_metric: row.Metric,
            interface_metric,
        });
    }
    Ok(out)
}

/// Queries all active IPv6 `::/0` default routes via `GetIpForwardTable2(AF_INET6)`.
pub fn query_default_routes_v6(
    adapters: &[AdapterIpSnapshot],
) -> WifiResult<Vec<DefaultRouteV6Entry>> {
    let mut table_ptr: *mut MIB_IPFORWARD_TABLE2 = null_mut();
    let rc = unsafe { GetIpForwardTable2(AF_INET6, &mut table_ptr) };
    if rc == ERROR_NOT_FOUND {
        return Ok(Vec::new());
    }
    if rc != NO_ERROR || table_ptr.is_null() {
        return Err(WifiError::Io(format!(
            "读取 Windows IPv6 路由表失败 (GetIpForwardTable2 code={rc})"
        )));
    }
    let _guard = MibTableGuard(table_ptr.cast());
    // SAFETY: `table_ptr` is non-null and holds `NumEntries` contiguous `MIB_IPFORWARD_ROW2` rows.
    let rows = unsafe {
        let count = (*table_ptr).NumEntries as usize;
        std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count)
    };

    let mut out = Vec::new();
    for row in rows {
        if row.DestinationPrefix.PrefixLength != 0 {
            continue;
        }
        // SAFETY: `GetIpForwardTable2(AF_INET6)` returns IPv6 rows whose `NextHop.Ipv6` is valid.
        let next_hop = unsafe { Ipv6Addr::from(row.NextHop.Ipv6.sin6_addr.u.Byte) };
        let interface_metric = adapters
            .iter()
            .find(|a| {
                (a.ipv6_if_index != 0 && a.ipv6_if_index == row.InterfaceIndex)
                    || (a.if_index != 0 && a.if_index == row.InterfaceIndex)
            })
            .map(|a| a.ipv6_metric)
            .unwrap_or(0);
        out.push(DefaultRouteV6Entry {
            if_index: row.InterfaceIndex,
            next_hop,
            route_metric: row.Metric,
            interface_metric,
        });
    }
    Ok(out)
}

fn to_sockaddr_inet(addr: SocketAddr) -> SOCKADDR_INET {
    let mut out: SOCKADDR_INET = unsafe { zeroed() };
    match normalize_socket_addr(addr) {
        SocketAddr::V4(v4) => {
            let b = v4.ip().octets();
            out.Ipv4 = SOCKADDR_IN {
                sin_family: AF_INET,
                sin_port: 0,
                sin_addr: IN_ADDR {
                    S_un: IN_ADDR_0 {
                        S_un_b: IN_ADDR_0_0 {
                            s_b1: b[0],
                            s_b2: b[1],
                            s_b3: b[2],
                            s_b4: b[3],
                        },
                    },
                },
                sin_zero: [0; 8],
            };
        }
        SocketAddr::V6(v6) => {
            out.Ipv6 = SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_port: 0,
                sin6_flowinfo: 0,
                sin6_addr: IN6_ADDR {
                    u: IN6_ADDR_0 {
                        Byte: v6.ip().octets(),
                    },
                },
                Anonymous: SOCKADDR_IN6_0 {
                    sin6_scope_id: v6.scope_id(),
                },
            };
        }
    }
    out
}

fn query_best_route_for_peer(
    peer: SocketAddr,
    local_addr: Option<SocketAddr>,
) -> WindowsPeerRouteProbe {
    crate::wifi::windows_ip::uplink_kind::resolve_windows_peer_route_with(
        peer,
        local_addr,
        |norm_peer, src_opt| {
            let dst = to_sockaddr_inet(norm_peer);
            let mut best_route: MIB_IPFORWARD_ROW2 = unsafe { zeroed() };
            let mut best_src: SOCKADDR_INET = unsafe { zeroed() };

            let rc = if let Some(src_sa) = src_opt {
                let src = to_sockaddr_inet(src_sa);
                unsafe { GetBestRoute2(null(), 0, &src, &dst, 0, &mut best_route, &mut best_src) }
            } else {
                unsafe { GetBestRoute2(null(), 0, null(), &dst, 0, &mut best_route, &mut best_src) }
            };
            if rc != NO_ERROR {
                return WindowsPeerRouteProbe::Unresolved;
            }
            if best_route.Loopback {
                return WindowsPeerRouteProbe::LocalHost;
            }
            if best_route.InterfaceIndex != 0 {
                WindowsPeerRouteProbe::Interface(best_route.InterfaceIndex)
            } else {
                WindowsPeerRouteProbe::Unresolved
            }
        },
    )
}

/// Queries live `GetBestRoute2` outbound routes for every resolved platform peer address in `hint`.
pub fn query_best_routes_for_hint(hint: &UplinkHint) -> Vec<WindowsPeerRouteProbe> {
    let local = hint.effective_local_addr();
    hint.effective_peer_addrs()
        .into_iter()
        .map(|peer| query_best_route_for_peer(peer, local))
        .collect()
}

/// Reads IPv4 `MIB_IPINTERFACE_ROW` attributes (`UseAutomaticMetric`, `Metric`,
/// `DisableDefaultRoutes`) via `GetIpInterfaceEntry`.
pub fn get_ip_interface_snapshot(if_index: u32) -> WifiResult<WindowsIpInterfaceSnapshot> {
    let mut row = MIB_IPINTERFACE_ROW::default();
    unsafe {
        InitializeIpInterfaceEntry(&mut row);
    }
    row.Family = AF_INET;
    row.InterfaceIndex = if_index;
    let rc = unsafe { GetIpInterfaceEntry(&mut row) };
    if rc != NO_ERROR {
        return Err(map_iphlp_error(rc, "GetIpInterfaceEntry"));
    }
    Ok(WindowsIpInterfaceSnapshot {
        use_automatic_metric: row.UseAutomaticMetric,
        metric: row.Metric,
        disable_default_routes: row.DisableDefaultRoutes,
    })
}

/// Applies `UseAutomaticMetric`, `Metric`, and `DisableDefaultRoutes` to an IPv4 interface via
/// `SetIpInterfaceEntry` (forcing `SitePrefixLength = 0` for IPv4 as required by Microsoft Learn).
/// Checks `permit.check()` immediately before the OS write.
pub fn apply_ip_interface_settings(
    if_index: u32,
    target: &WindowsIpInterfaceSnapshot,
    permit: &dyn WifiWritePermit,
) -> WifiResult<()> {
    permit.check()?;
    let mut row = MIB_IPINTERFACE_ROW::default();
    unsafe {
        InitializeIpInterfaceEntry(&mut row);
    }
    row.Family = AF_INET;
    row.InterfaceIndex = if_index;
    let get_rc = unsafe { GetIpInterfaceEntry(&mut row) };
    if get_rc != NO_ERROR {
        return Err(map_iphlp_error(get_rc, "GetIpInterfaceEntry"));
    }
    // Microsoft Learn (`SetIpInterfaceEntry`): "For IPv4, the SitePrefixLength member must be set to 0."
    row.SitePrefixLength = 0;
    row.UseAutomaticMetric = target.use_automatic_metric;
    row.Metric = target.metric;
    row.DisableDefaultRoutes = target.disable_default_routes;

    permit.check()?;
    let set_rc = unsafe { SetIpInterfaceEntry(&mut row) };
    if set_rc != NO_ERROR {
        return Err(map_iphlp_error(set_rc, "SetIpInterfaceEntry"));
    }
    Ok(())
}

/// Deletes any IPv4 `0.0.0.0/0` default routes currently attached to `if_index`.
/// Checks `permit.check()` before every `DeleteIpForwardEntry2` call.
pub fn delete_default_routes_for_interface(
    if_index: u32,
    permit: &dyn WifiWritePermit,
) -> WifiResult<usize> {
    permit.check()?;
    let mut table_ptr: *mut MIB_IPFORWARD_TABLE2 = null_mut();
    let rc = unsafe { GetIpForwardTable2(AF_INET, &mut table_ptr) };
    if rc == ERROR_NOT_FOUND {
        return Ok(0);
    }
    if rc != NO_ERROR || table_ptr.is_null() {
        return Err(WifiError::Io(format!(
            "读取 Windows IPv4 路由表失败 (GetIpForwardTable2 code={rc})"
        )));
    }
    let _guard = MibTableGuard(table_ptr.cast());
    // SAFETY: `table_ptr` is valid and holds `NumEntries` rows.
    let rows = unsafe {
        let count = (*table_ptr).NumEntries as usize;
        std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count)
    };

    let mut deleted = 0usize;
    for row in rows {
        if row.InterfaceIndex == if_index && row.DestinationPrefix.PrefixLength == 0 {
            permit.check()?;
            let del_rc = unsafe { DeleteIpForwardEntry2(row) };
            if del_rc == NO_ERROR {
                deleted += 1;
            } else if del_rc != ERROR_NOT_FOUND && del_rc != ERROR_FILE_NOT_FOUND {
                return Err(map_iphlp_error(del_rc, "DeleteIpForwardEntry2"));
            }
        }
    }
    Ok(deleted)
}

/// Reads per-interface IPv4 DNS settings via `GetInterfaceDnsSettings` (Win10 18362+ / Win11).
pub fn get_dns_settings_snapshot(raw_guid: RawGuid) -> WifiResult<WindowsDnsSnapshot> {
    let guid: GUID = raw_guid.into();
    let mut settings = DNS_INTERFACE_SETTINGS {
        Version: DNS_INTERFACE_SETTINGS_VERSION1,
        ..Default::default()
    };
    let rc = unsafe { GetInterfaceDnsSettings(guid, &mut settings) };
    if rc != NO_ERROR {
        return Err(map_iphlp_error(rc, "GetInterfaceDnsSettings"));
    }
    let _guard = DnsSettingsGuard(&mut settings);
    let s = &*_guard.0;
    Ok(WindowsDnsSnapshot {
        domain: read_pwstr_opt(s.Domain),
        name_server: read_pwstr_opt(s.NameServer),
        search_list: read_pwstr_opt(s.SearchList),
        registration_enabled: s.RegistrationEnabled,
        register_adapter_name: s.RegisterAdapterName,
        enable_llmnr: s.EnableLLMNR,
        query_adapter_name: s.QueryAdapterName,
        profile_name_server: read_pwstr_opt(s.ProfileNameServer),
    })
}

/// Applies per-interface IPv4 DNS settings via `SetInterfaceDnsSettings` (Win10 19041+ / Win11).
/// Checks `permit.check()` immediately before the OS write.
pub fn apply_dns_settings(
    raw_guid: RawGuid,
    target: &WindowsDnsSnapshot,
    permit: &dyn WifiWritePermit,
) -> WifiResult<()> {
    permit.check()?;
    let guid: GUID = raw_guid.into();
    let mut domain_w = to_wide_nul(target.domain.as_deref().unwrap_or(""));
    let mut ns_w = to_wide_nul(target.name_server.as_deref().unwrap_or(""));
    let mut search_w = to_wide_nul(target.search_list.as_deref().unwrap_or(""));
    let mut profile_ns_w = target.profile_name_server.as_deref().map(to_wide_nul);

    let mut flags: u64 = (DNS_SETTING_DOMAIN
        | DNS_SETTING_NAMESERVER
        | DNS_SETTING_SEARCHLIST
        | DNS_SETTING_REGISTRATION_ENABLED
        | DNS_SETTING_REGISTER_ADAPTER_NAME
        | DNS_SETTINGS_ENABLE_LLMNR
        | DNS_SETTINGS_QUERY_ADAPTER_NAME) as u64;
    if profile_ns_w.is_some() {
        flags |= DNS_SETTING_PROFILE_NAMESERVER as u64;
    }

    let settings = DNS_INTERFACE_SETTINGS {
        Version: DNS_INTERFACE_SETTINGS_VERSION1,
        Flags: flags,
        Domain: domain_w.as_mut_ptr(),
        NameServer: ns_w.as_mut_ptr(),
        SearchList: search_w.as_mut_ptr(),
        RegistrationEnabled: target.registration_enabled,
        RegisterAdapterName: target.register_adapter_name,
        EnableLLMNR: target.enable_llmnr,
        QueryAdapterName: target.query_adapter_name,
        ProfileNameServer: profile_ns_w.as_mut().map_or(null_mut(), Vec::as_mut_ptr),
    };

    permit.check()?;
    let rc = unsafe { SetInterfaceDnsSettings(guid, &settings) };
    if rc != NO_ERROR {
        return Err(map_iphlp_error(rc, "SetInterfaceDnsSettings"));
    }
    Ok(())
}

/// Read-only check of the Windows machine-level Location consent store registry value
/// (`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location`).
pub fn read_machine_location_consent() -> LocationConsentState {
    let subkey = to_wide_nul(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location",
    );
    let mut hkey: HKEY = null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
    if rc != NO_ERROR || hkey.is_null() {
        return LocationConsentState::Unknown(format!("RegOpenKeyExW code={rc}"));
    }
    let _guard = RegKeyGuard(hkey);

    let val_name = to_wide_nul("Value");
    let mut val_type: u32 = 0;
    let mut byte_len: u32 = 0;
    let rc_size = unsafe {
        RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null(),
            &mut val_type,
            null_mut(),
            &mut byte_len,
        )
    };
    if rc_size != NO_ERROR || val_type != REG_SZ || !(2..=256).contains(&byte_len) {
        return LocationConsentState::Unknown(format!(
            "RegQueryValueExW code={rc_size} type={val_type} len={byte_len}"
        ));
    }

    let mut raw = vec![0u8; byte_len as usize];
    let rc_read = unsafe {
        RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null(),
            &mut val_type,
            raw.as_mut_ptr(),
            &mut byte_len,
        )
    };
    if rc_read != NO_ERROR {
        return LocationConsentState::Unknown(format!("RegQueryValueExW read code={rc_read}"));
    }
    let wide: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    let nul_pos = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    let text = String::from_utf16_lossy(&wide[..nul_pos]).trim().to_owned();
    if text.eq_ignore_ascii_case("Allow") {
        LocationConsentState::Allowed
    } else if text.eq_ignore_ascii_case("Deny") {
        LocationConsentState::Denied
    } else {
        LocationConsentState::Unknown(text)
    }
}

/// Returns `true` if `err` indicates a Win32 missing-interface error (`ERROR_NOT_FOUND` or
/// `ERROR_FILE_NOT_FOUND`), used during startup recovery when a USB Wi-Fi NIC was unplugged.
pub fn is_interface_missing_error(err: &WifiError) -> bool {
    matches!(err, WifiError::NicNotFound(_))
}

fn map_iphlp_error(code: u32, op: &str) -> WifiError {
    match code {
        ERROR_ACCESS_DENIED => {
            WifiError::PermissionDenied(format!("缺少管理员权限执行 {op} (code={code})"))
        }
        ERROR_NOT_FOUND | ERROR_FILE_NOT_FOUND => {
            WifiError::NicNotFound(format!("未找到目标网络接口 ({op}, code={code})"))
        }
        other => WifiError::Io(format!("Windows 网络接口操作失败 ({op}, code={other})")),
    }
}

fn extract_ipv4(sock_addr: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
    if sock_addr.lpSockaddr.is_null()
        || (sock_addr.iSockaddrLength as usize) < size_of::<SOCKADDR_IN>()
    {
        return None;
    }
    // SAFETY: Non-null pointer and validated byte length for `SOCKADDR_IN`.
    let sa_family = unsafe { (*sock_addr.lpSockaddr).sa_family };
    if sa_family != AF_INET {
        return None;
    }
    let sin = unsafe { &*sock_addr.lpSockaddr.cast::<SOCKADDR_IN>() };
    let b = unsafe { sin.sin_addr.S_un.S_un_b };
    Some(Ipv4Addr::new(b.s_b1, b.s_b2, b.s_b3, b.s_b4))
}

fn extract_ipv6(sock_addr: &SOCKET_ADDRESS) -> Option<Ipv6Addr> {
    if sock_addr.lpSockaddr.is_null()
        || (sock_addr.iSockaddrLength as usize) < size_of::<SOCKADDR_IN6>()
    {
        return None;
    }
    // SAFETY: Non-null pointer and validated byte length for `SOCKADDR_IN6`.
    let sa_family = unsafe { (*sock_addr.lpSockaddr).sa_family };
    if sa_family != AF_INET6 {
        return None;
    }
    let sin6 = unsafe { &*sock_addr.lpSockaddr.cast::<SOCKADDR_IN6>() };
    let bytes = unsafe { sin6.sin6_addr.u.Byte };
    Some(Ipv6Addr::from(bytes))
}

fn read_pwstr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: Caller supplies a NUL-terminated UTF-16 string owned by Windows.
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 && len < 4096 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

fn read_pwstr_opt(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(read_pwstr(ptr))
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Queries live adapters (`GetAdaptersAddresses` + `GetIfEntry2`), active IPv4 & IPv6 default
/// routes, and `GetBestRoute2` peer routes using an explicit `wlan_nic_ids` set so enumeration and
/// pre-write checks always share identical WLAN evidence.
pub(crate) fn snapshot_uplink_protection_with_wlan(
    uplink_hint: &UplinkHint,
    wlan_nic_ids: HashSet<String>,
) -> WifiResult<UplinkProtectionSnapshot> {
    let adapters = query_adapter_ip_snapshots()?;
    let default_routes = query_default_routes_v4(&adapters)?;
    let default_routes_v6 = query_default_routes_v6(&adapters)?;
    let peer_probes = query_best_routes_for_hint(uplink_hint);
    let best_if = match peer_probes.as_slice() {
        [WindowsPeerRouteProbe::Interface(idx)] => Some(*idx),
        _ => None,
    };
    Ok(UplinkProtectionSnapshot::build_with_v6(
        uplink_hint.clone(),
        adapters,
        default_routes,
        default_routes_v6,
        best_if,
    )
    .with_peer_route_probes(peer_probes)
    .with_wlan_nic_ids(wlan_nic_ids))
}

/// Queries live WLAN interface GUIDs alongside adapters, IPv4 & IPv6 default routes, and
/// `GetBestRoute2` peer routes. Strictly fail-closed on any query error.
pub(crate) fn snapshot_uplink_protection(
    uplink_hint: &UplinkHint,
) -> WifiResult<UplinkProtectionSnapshot> {
    let handle = WlanHandle::open()?;
    let raw_ifaces = enum_wlan_interfaces(&handle)?;
    let wlan_nic_ids: HashSet<String> = raw_ifaces
        .into_iter()
        .map(|iface| canonical_nic_key(&format_guid(iface.guid)))
        .collect();
    snapshot_uplink_protection_with_wlan(uplink_hint, wlan_nic_ids)
}
