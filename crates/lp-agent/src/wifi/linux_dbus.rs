//! NetworkManager D-Bus activation state-machine watcher, positive post-activation isolation
//! verifier, IP4/DHCP4 lease readers, and safe volatile-connection cleanup helpers for
//! [`crate::wifi::linux`].

use crate::{
    agent_warn,
    wifi::{
        Ipv4Cidr, WifiError, WifiLease, WifiResult,
        linux::{
            dbus_client::{NmActivationSignal, NmDbusClient, NmSignalStream},
            isolation::{extract_linux_isolation_evidence, verify_linux_isolation_evidence},
            nm::{
                NM_ACTIVE_CONNECTION_STATE_ACTIVATED, NM_ACTIVE_CONNECTION_STATE_DEACTIVATED,
                NM_DEVICE_STATE_ACTIVATED, NM_DEVICE_STATE_DISCONNECTED, NM_DEVICE_STATE_FAILED,
                NM_DEVICE_STATE_IP_CHECK, NM_DEVICE_STATE_IP_CONFIG, NM_DEVICE_STATE_NEED_AUTH,
                NM_IFACE_ACCESS_POINT, NM_IFACE_ACTIVE_CONN, NM_IFACE_DEVICE,
                NM_IFACE_DEVICE_WIRELESS, NM_IFACE_DHCP4_CONFIG, NM_IFACE_IP4_CONFIG,
                NM_IFACE_IP6_CONFIG, NM_IFACE_SETTINGS_CONN, decode_ssid_bytes,
                is_agent_leftover_settings_profile, is_valid_object_path,
                map_active_connection_reason, map_device_state_reason, normalize_mac_str,
                parse_dhcp4_options, parse_ip4_config, prop_bool, prop_bytes, prop_object_path,
                prop_str, prop_u32,
            },
        },
        permit::{WifiPermitLease, WifiWritePermit},
    },
};
use std::{collections::HashMap, ffi::CString, net::Ipv4Addr, time::Duration};
use tokio::time::Instant;
use zbus::{OwnedObjectPath, OwnedVariant};

pub(super) const DBUS_CALL_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const ACTIVATION_POLL_INTERVAL: Duration = Duration::from_millis(250);
pub(super) const SIGNAL_QUEUE_CAPACITY: usize = 64;

pub(crate) struct ResolvedWifiDevice {
    pub path: OwnedObjectPath,
    pub interface: String,
    pub ip_interface: String,
    pub if_index: Option<u32>,
    pub managed: bool,
    pub nm_state: u32,
    pub active_connection: Option<OwnedObjectPath>,
    pub ip4_config: Option<OwnedObjectPath>,
    pub ip6_config: Option<OwnedObjectPath>,
    pub dhcp4_config: Option<OwnedObjectPath>,
    pub ipv4_addrs: Vec<Ipv4Cidr>,
    pub is_primary_uplink: bool,
    pub global_wifi_enabled: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn wait_for_activation(
    client: &dyn NmDbusClient,
    dev: &ResolvedWifiDevice,
    active_conn_path: &OwnedObjectPath,
    ssid: &str,
    requested_bssid: Option<&str>,
    timeout: Duration,
    state_stream: &mut dyn NmSignalStream,
    permit: &WifiPermitLease,
) -> WifiResult<WifiLease> {
    permit.check()?;
    let mut ac_stream = client
        .subscribe_active_conn_state_changed(active_conn_path.as_str())
        .await;

    let deadline = Instant::now() + timeout;
    let mut last_state = dev.nm_state;
    let mut last_reason = 0u32;

    loop {
        permit.check()?;
        if let Some(outcome) = check_activation_state(
            client,
            dev,
            active_conn_path,
            ssid,
            requested_bssid,
            last_reason,
        )
        .await
        {
            permit.check()?;
            return outcome;
        }

        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            return Err(timeout_error_for_state(last_state));
        };
        if rem.is_zero() {
            return Err(timeout_error_for_state(last_state));
        }

        let poll_wait = ACTIVATION_POLL_INTERVAL.min(rem);
        tokio::select! {
            biased;
            err = permit.wait_revoked() => return Err(err),
            maybe_sig = state_stream.next_signal() => {
                let Some(NmActivationSignal::DeviceStateChanged { new_state, reason, .. }) = maybe_sig else {
                    continue;
                };
                last_state = new_state;
                if reason != 0 {
                    last_reason = reason;
                }
                if new_state == NM_DEVICE_STATE_NEED_AUTH
                    && device_event_belongs_to_activation(client, dev, active_conn_path).await
                {
                    return Err(WifiError::AuthFailed("无线网络认证失败（密码错误）".into()));
                }
                if new_state == NM_DEVICE_STATE_FAILED
                    && device_event_belongs_to_activation(client, dev, active_conn_path).await
                {
                    return Err(map_device_state_reason(reason, ssid));
                }
                if new_state == NM_DEVICE_STATE_DISCONNECTED
                    && reason != 0
                    && !is_active_connection_alive(client, active_conn_path).await
                {
                    return Err(map_device_state_reason(reason, ssid));
                }
            }
            maybe_ac = async {
                match ac_stream.as_deref_mut() {
                    Some(stream) => stream.next_signal().await,
                    None => std::future::pending().await,
                }
            } => {
                let Some(NmActivationSignal::ActiveConnStateChanged { state: ac_state, reason: ac_reason }) = maybe_ac else {
                    ac_stream = None;
                    continue;
                };
                if ac_state == NM_ACTIVE_CONNECTION_STATE_DEACTIVATED {
                    return Err(if last_reason != 0 {
                        map_device_state_reason(last_reason, ssid)
                    } else {
                        map_active_connection_reason(ac_reason, ssid)
                    });
                }
            }
            () = tokio::time::sleep(poll_wait) => {}
        }
    }
}

async fn check_activation_state(
    client: &dyn NmDbusClient,
    dev: &ResolvedWifiDevice,
    active_conn_path: &OwnedObjectPath,
    ssid: &str,
    requested_bssid: Option<&str>,
    last_reason: u32,
) -> Option<WifiResult<WifiLease>> {
    let ac_state = client
        .get_prop(active_conn_path.as_str(), NM_IFACE_ACTIVE_CONN, "State")
        .await
        .ok()
        .and_then(|v| u32::try_from(v).ok());

    let dev_props = client
        .get_all_props(dev.path.as_str(), NM_IFACE_DEVICE)
        .await
        .ok();
    let dev_state = dev_props.as_ref().and_then(|p| prop_u32(p, "State"));
    let dev_reason = dev_props
        .as_ref()
        .and_then(|p| p.get("StateReason"))
        .and_then(|v| <(u32, u32)>::try_from(v.clone()).ok())
        .map(|(_, r)| r)
        .unwrap_or(last_reason);
    let current_ac = dev_props
        .as_ref()
        .and_then(|p| prop_object_path(p, "ActiveConnection"))
        .filter(|p| is_valid_object_path(Some(p.as_str())));
    let device_matches_ours = current_ac.as_ref() == Some(active_conn_path);

    if device_matches_ours && dev_state == Some(NM_DEVICE_STATE_NEED_AUTH) {
        return Some(Err(WifiError::AuthFailed(
            "无线网络认证失败（密码错误）".into(),
        )));
    }
    if device_matches_ours && dev_state == Some(NM_DEVICE_STATE_FAILED) {
        return Some(Err(map_device_state_reason(dev_reason, ssid)));
    }

    if ac_state.is_none() || ac_state == Some(NM_ACTIVE_CONNECTION_STATE_DEACTIVATED) {
        let effective_reason = if dev_reason != 0 {
            dev_reason
        } else {
            last_reason
        };
        return Some(Err(if effective_reason != 0 {
            map_device_state_reason(effective_reason, ssid)
        } else {
            WifiError::Disconnected("无线直连激活已终止".into())
        }));
    }

    if (ac_state == Some(NM_ACTIVE_CONNECTION_STATE_ACTIVATED)
        || (device_matches_ours && dev_state == Some(NM_DEVICE_STATE_ACTIVATED)))
        && let Some(lease) = read_live_lease(
            client,
            dev,
            Some(active_conn_path),
            Some(ssid),
            requested_bssid,
        )
        .await
    {
        if let Err(err) = verify_live_linux_activation_isolated(client, dev, active_conn_path).await
        {
            return Some(Err(err));
        }
        return Some(Ok(lease));
    }
    None
}

async fn verify_live_linux_activation_isolated(
    client: &dyn NmDbusClient,
    dev: &ResolvedWifiDevice,
    active_conn_path: &OwnedObjectPath,
) -> WifiResult<()> {
    let ac_props = client
        .get_all_props(active_conn_path.as_str(), NM_IFACE_ACTIVE_CONN)
        .await
        .map_err(|err| WifiError::Io(format!("读取激活连接隔离属性失败：{err}")))?;
    let ip4_path = prop_object_path(&ac_props, "Ip4Config")
        .filter(|p| is_valid_object_path(Some(p.as_str())))
        .or_else(|| dev.ip4_config.clone())
        .or(
            match client
                .get_prop(dev.path.as_str(), NM_IFACE_DEVICE, "Ip4Config")
                .await
            {
                Ok(v) => OwnedObjectPath::try_from(v)
                    .ok()
                    .filter(|p| is_valid_object_path(Some(p.as_str()))),
                Err(_) => None,
            },
        )
        .ok_or_else(|| WifiError::Io("缺少副网卡 IP4Config，无法核实 DNS 与路由隔离状态".into()))?;
    let ip4_props = client
        .get_all_props(ip4_path.as_str(), NM_IFACE_IP4_CONFIG)
        .await
        .map_err(|err| WifiError::Io(format!("读取副网卡 IP4Config 隔离属性失败：{err}")))?;

    let ip6_path = prop_object_path(&ac_props, "Ip6Config")
        .filter(|p| is_valid_object_path(Some(p.as_str())))
        .or_else(|| dev.ip6_config.clone())
        .or(
            match client
                .get_prop(dev.path.as_str(), NM_IFACE_DEVICE, "Ip6Config")
                .await
            {
                Ok(v) => OwnedObjectPath::try_from(v)
                    .ok()
                    .filter(|p| is_valid_object_path(Some(p.as_str()))),
                Err(_) => None,
            },
        );
    let ip6_props = match ip6_path {
        Some(path) => Some(
            client
                .get_all_props(path.as_str(), NM_IFACE_IP6_CONFIG)
                .await
                .map_err(|err| {
                    WifiError::Io(format!("读取副网卡 IP6Config 隔离属性失败：{err}"))
                })?,
        ),
        None => None,
    };

    let evidence = extract_linux_isolation_evidence(&ac_props, &ip4_props, ip6_props.as_ref())?;
    let live_routes = client
        .query_live_route_snapshot(None)
        .await
        .map_err(|err| WifiError::Io(format!("读取内核路由表核实副网卡隔离失败：{err}")))?;
    verify_linux_isolation_evidence(&evidence, dev.if_index, Some(&live_routes.default_routes))
}

async fn device_event_belongs_to_activation(
    client: &dyn NmDbusClient,
    dev: &ResolvedWifiDevice,
    active_conn_path: &OwnedObjectPath,
) -> bool {
    let current_ac = client
        .get_prop(dev.path.as_str(), NM_IFACE_DEVICE, "ActiveConnection")
        .await
        .ok()
        .and_then(|v| OwnedObjectPath::try_from(v).ok())
        .filter(|p| is_valid_object_path(Some(p.as_str())));
    current_ac.as_ref() == Some(active_conn_path)
        || !is_active_connection_alive(client, active_conn_path).await
}

async fn is_active_connection_alive(
    client: &dyn NmDbusClient,
    active_conn_path: &OwnedObjectPath,
) -> bool {
    match client
        .get_prop(active_conn_path.as_str(), NM_IFACE_ACTIVE_CONN, "State")
        .await
    {
        Ok(val) => u32::try_from(val)
            .ok()
            .is_some_and(|st| st != NM_ACTIVE_CONNECTION_STATE_DEACTIVATED),
        Err(_) => false,
    }
}

pub(super) fn timeout_error_for_state(last_state: u32) -> WifiError {
    if matches!(
        last_state,
        NM_DEVICE_STATE_IP_CONFIG | NM_DEVICE_STATE_IP_CHECK
    ) {
        WifiError::DhcpFailed("等待 DHCP 分配 IPv4 地址超时".into())
    } else {
        WifiError::Timeout("等待无线直连关联超时".into())
    }
}

pub(super) async fn read_live_lease(
    client: &dyn NmDbusClient,
    dev: &ResolvedWifiDevice,
    active_conn_path: Option<&OwnedObjectPath>,
    fallback_ssid: Option<&str>,
    fallback_bssid: Option<&str>,
) -> Option<WifiLease> {
    let ac_props = match active_conn_path {
        Some(path) => client
            .get_all_props(path.as_str(), NM_IFACE_ACTIVE_CONN)
            .await
            .ok(),
        None => None,
    };
    let ip4_path = ac_props
        .as_ref()
        .and_then(|p| prop_object_path(p, "Ip4Config"))
        .filter(|p| is_valid_object_path(Some(p.as_str())))
        .or_else(|| dev.ip4_config.clone())
        .or(
            match client
                .get_prop(dev.path.as_str(), NM_IFACE_DEVICE, "Ip4Config")
                .await
            {
                Ok(v) => OwnedObjectPath::try_from(v)
                    .ok()
                    .filter(|p| is_valid_object_path(Some(p.as_str()))),
                Err(_) => None,
            },
        )?;

    let (addrs, ip4_gateway) = read_ip4_config(client, ip4_path.as_str()).await;
    let primary_addr = addrs
        .into_iter()
        .find(|c| !c.addr.is_unspecified() && !c.addr.is_loopback())?;

    let dhcp4_path = ac_props
        .as_ref()
        .and_then(|p| prop_object_path(p, "Dhcp4Config"))
        .filter(|p| is_valid_object_path(Some(p.as_str())))
        .or_else(|| dev.dhcp4_config.clone())
        .or(
            match client
                .get_prop(dev.path.as_str(), NM_IFACE_DEVICE, "Dhcp4Config")
                .await
            {
                Ok(v) => OwnedObjectPath::try_from(v)
                    .ok()
                    .filter(|p| is_valid_object_path(Some(p.as_str()))),
                Err(_) => None,
            },
        );
    let (dhcp_server_ip, dhcp_router_ip) = match dhcp4_path {
        Some(path) => read_dhcp4_config(client, path.as_str()).await,
        None => (None, None),
    };

    let (ap_ssid, ap_bssid) = match client
        .get_prop(
            dev.path.as_str(),
            NM_IFACE_DEVICE_WIRELESS,
            "ActiveAccessPoint",
        )
        .await
        .ok()
        .and_then(|v| OwnedObjectPath::try_from(v).ok())
        .filter(|p| is_valid_object_path(Some(p.as_str())))
    {
        Some(ap_path) => read_ap_ssid_and_bssid(client, ap_path.as_str()).await,
        None => (None, None),
    };

    let ssid = ap_ssid
        .or_else(|| fallback_ssid.map(str::to_owned))
        .unwrap_or_default();
    if ssid.is_empty() {
        return None;
    }
    let bssid = ap_bssid.or_else(|| fallback_bssid.and_then(normalize_mac_str));
    let iface_name = if dev.ip_interface.is_empty() {
        dev.interface.clone()
    } else {
        dev.ip_interface.clone()
    };

    Some(WifiLease {
        nic_id: dev.interface.clone(),
        interface_name: Some(iface_name),
        if_index: dev.if_index,
        ssid,
        bssid,
        local_ip: primary_addr.addr,
        prefix_len: primary_addr.prefix_len,
        dhcp_server_ip,
        gateway_ip: ip4_gateway.or(dhcp_router_ip),
        mock_endpoints: None,
    })
}

pub(super) async fn deactivate_and_cleanup_connection(
    client: &dyn NmDbusClient,
    active_conn_path: &OwnedObjectPath,
    settings_path: Option<&OwnedObjectPath>,
    permit: &dyn WifiWritePermit,
) -> WifiResult<()> {
    let mut first_err: Option<WifiError> = None;
    if is_valid_object_path(Some(active_conn_path.as_str())) {
        permit.check()?;
        if let Err(err) = client
            .deactivate_connection(active_conn_path.as_str())
            .await
        {
            let text = err.to_string();
            let lower = text.to_ascii_lowercase();
            if !lower.contains("notactive")
                && !lower.contains("unknownobject")
                && !lower.contains("not found")
            {
                agent_warn!("wifi", "停用 NetworkManager 临时连接失败 reason={text}");
                first_err = Some(err);
            }
        }
    }
    if let Some(path) = settings_path
        && let Err(err) = delete_if_agent_volatile_profile(client, path, permit).await
        && first_err.is_none()
    {
        first_err = Some(err);
    }
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

pub(super) async fn inspect_is_agent_volatile_profile(
    client: &dyn NmDbusClient,
    settings_path: &OwnedObjectPath,
) -> WifiResult<bool> {
    if !is_valid_object_path(Some(settings_path.as_str())) {
        return Ok(false);
    }
    let props = match client
        .get_all_props(settings_path.as_str(), NM_IFACE_SETTINGS_CONN)
        .await
    {
        Ok(props) => props,
        Err(err) => {
            let lower = err.to_string().to_ascii_lowercase();
            if lower.contains("unknownobject") || lower.contains("not found") {
                return Ok(false);
            }
            return Err(WifiError::Io(format!("读取临时配置属性失败：{err}")));
        }
    };
    let unsaved = prop_bool(&props, "Unsaved").unwrap_or(false);
    let flags = prop_u32(&props, "Flags").unwrap_or(0);
    let filename = prop_str(&props, "Filename").unwrap_or_default();

    let settings = match client.get_connection_settings(settings_path.as_str()).await {
        Ok(s) => s,
        Err(err) => {
            let lower = err.to_string().to_ascii_lowercase();
            if lower.contains("unknownobject") || lower.contains("not found") {
                return Ok(false);
            }
            return Err(WifiError::Io(format!("读取临时配置内容失败：{err}")));
        }
    };
    let Some(id) = settings
        .get("connection")
        .and_then(|sec| prop_str(sec, "id"))
    else {
        return Ok(false);
    };
    Ok(is_agent_leftover_settings_profile(
        &id, unsaved, flags, &filename,
    ))
}

pub(super) async fn delete_if_agent_volatile_profile(
    client: &dyn NmDbusClient,
    settings_path: &OwnedObjectPath,
    permit: &dyn WifiWritePermit,
) -> WifiResult<()> {
    if !inspect_is_agent_volatile_profile(client, settings_path).await? {
        return Ok(());
    }
    permit.check()?;
    match client
        .delete_settings_connection(settings_path.as_str())
        .await
    {
        Ok(()) => Ok(()),
        Err(err) => {
            let lower = err.to_string().to_ascii_lowercase();
            if lower.contains("unknownobject") || lower.contains("not found") {
                Ok(())
            } else {
                Err(WifiError::Io(format!("删除临时无线配置失败：{err}")))
            }
        }
    }
}

pub(super) async fn read_ap_ssid(client: &dyn NmDbusClient, ap_path: &str) -> Option<String> {
    let val = client
        .get_prop(ap_path, NM_IFACE_ACCESS_POINT, "Ssid")
        .await
        .ok()?;
    let bytes = Vec::<u8>::try_from(val).ok()?;
    decode_ssid_bytes(&bytes)
}

async fn read_ap_ssid_and_bssid(
    client: &dyn NmDbusClient,
    ap_path: &str,
) -> (Option<String>, Option<String>) {
    let Ok(props) = client.get_all_props(ap_path, NM_IFACE_ACCESS_POINT).await else {
        return (None, None);
    };
    let ssid = prop_bytes(&props, "Ssid").and_then(|b| decode_ssid_bytes(&b));
    let bssid = prop_str(&props, "HwAddress").and_then(|raw| normalize_mac_str(&raw));
    (ssid, bssid)
}

pub(super) async fn try_read_ip4_config(
    client: &dyn NmDbusClient,
    ip4_path: &str,
) -> WifiResult<(Vec<Ipv4Cidr>, Option<Ipv4Addr>)> {
    let props = client.get_all_props(ip4_path, NM_IFACE_IP4_CONFIG).await?;
    Ok(parse_ip4_config(&props))
}

pub(super) async fn read_ip4_config(
    client: &dyn NmDbusClient,
    ip4_path: &str,
) -> (Vec<Ipv4Cidr>, Option<Ipv4Addr>) {
    try_read_ip4_config(client, ip4_path)
        .await
        .unwrap_or_else(|_| (Vec::new(), None))
}

async fn read_dhcp4_config(
    client: &dyn NmDbusClient,
    dhcp4_path: &str,
) -> (Option<Ipv4Addr>, Option<Ipv4Addr>) {
    let Ok(val) = client
        .get_prop(dhcp4_path, NM_IFACE_DHCP4_CONFIG, "Options")
        .await
    else {
        return (None, None);
    };
    let Ok(options) = HashMap::<String, OwnedVariant>::try_from(val) else {
        return (None, None);
    };
    parse_dhcp4_options(&options)
}

pub(super) fn linux_if_nametoindex(ifname: &str) -> Option<u32> {
    let c_name = CString::new(ifname).ok()?;
    // SAFETY: `c_name` is a valid NUL-terminated string; `if_nametoindex` performs a read-only
    // interface-name-to-index lookup without modifying network configuration.
    let idx = unsafe { libc::if_nametoindex(c_name.as_ptr()) };
    (idx != 0).then_some(idx)
}
