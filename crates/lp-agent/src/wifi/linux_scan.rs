//! NetworkManager Wi-Fi interface enumeration, primary-uplink snapshot inspection, and bounded
//! `RequestScan` + `GetAllAccessPoints` scanning for [`crate::wifi::linux`].

use crate::{
    agent_warn,
    wifi::{
        PrimaryUplinkKind, UplinkHint, WifiError, WifiHostSnapshot, WifiInterfaceInfo, WifiResult,
        linux::{
            LinuxWifiDirectBackend, TrackedNmConnection,
            dbus::{ResolvedWifiDevice, read_ap_ssid, try_read_ip4_config},
            guard::{
                LinuxDeviceSummary, classify_linux_primary_uplink_with_routes,
                classify_linux_wifi_device, guard_linux_scan,
            },
            net::{enrich_hint_with_live_routes, lookup_sysfs_evidence},
            nm::{
                NM_DEVICE_TYPE_WIFI, NM_IFACE_ACCESS_POINT, NM_IFACE_ACTIVE_CONN, NM_IFACE_DEVICE,
                NM_IFACE_DEVICE_WIRELESS, NM_IFACE_MANAGER, NM_OBJECT_PATH,
                deduplicate_and_sort_aps, device_is_primary_uplink, is_valid_object_path,
                map_device_state, normalize_mac_str, parse_scanned_ap, prop_bool, prop_object_path,
                prop_object_paths, prop_str, prop_u32,
            },
        },
        permit::WifiPermitLease,
        uplink::is_virtual_wifi_name,
    },
};
use lp_agent_proto::ScannedWifiAp;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use zbus::{OwnedObjectPath, OwnedVariant};

#[derive(Debug, Clone)]
pub(crate) struct ActiveConnectionSnapshot {
    pub path: OwnedObjectPath,
    pub id: Option<String>,
    pub uuid: Option<String>,
    pub connection_path: Option<OwnedObjectPath>,
    pub devices: Vec<OwnedObjectPath>,
    pub is_primary: bool,
    pub default4: bool,
    pub default6: bool,
}

impl ActiveConnectionSnapshot {
    /// Returns `true` ONLY when this live NM `Connection.Active` matches EVERY ownership identity
    /// field of the activation instance recorded by this agent process.
    pub(crate) fn matches_tracked(&self, tracked: &TrackedNmConnection) -> bool {
        self.path == tracked.active_connection_path
            && self.id.as_deref() == Some(tracked.connection_id.as_str())
            && self.uuid.as_deref() == Some(tracked.connection_uuid.as_str())
            && self.connection_path.as_ref() == Some(&tracked.settings_path)
            && self.devices.contains(&tracked.device_path)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ManagerSnapshot {
    pub devices: Vec<OwnedObjectPath>,
    pub primary_connection: Option<OwnedObjectPath>,
    pub active_details: Vec<ActiveConnectionSnapshot>,
    pub global_wifi_enabled: bool,
    pub protected_device_paths: HashSet<String>,
    pub protected_settings_paths: HashSet<String>,
}

impl ManagerSnapshot {
    /// Returns `true` if `active_conn_path` is the primary connection, carries a default IPv4/IPv6
    /// route, or is attached to any protected primary-uplink device.
    #[cfg(test)]
    pub(super) fn is_active_connection_protected(&self, active_conn_path: &str) -> bool {
        if self
            .primary_connection
            .as_ref()
            .is_some_and(|p| p.as_str() == active_conn_path)
        {
            return true;
        }
        self.active_details
            .iter()
            .find(|ac| ac.path.as_str() == active_conn_path)
            .is_some_and(|ac| {
                ac.is_primary
                    || ac.default4
                    || ac.default6
                    || ac
                        .devices
                        .iter()
                        .any(|d| self.protected_device_paths.contains(d.as_str()))
            })
    }

    /// Returns `true` when at least one primary-uplink device or concrete non-loopback uplink
    /// hint is known (from NM `PrimaryConnection`/`Default`/`Default6` or [`UplinkHint`]).
    ///
    /// When `false`, primary-uplink identity is unknown and all active NIC mutations must fail
    /// closed.
    pub(super) fn has_primary_uplink_evidence(&self, uplink_hint: Option<&UplinkHint>) -> bool {
        !self.protected_device_paths.is_empty()
            || uplink_hint.is_some_and(UplinkHint::identifies_interface)
    }

    /// Returns device paths protected by ANY active connection OTHER than `excluded_ac_path`.
    pub(super) fn protected_device_paths_excluding(
        &self,
        excluded_ac_path: &str,
    ) -> HashSet<String> {
        let mut out = HashSet::new();
        for ac in &self.active_details {
            if ac.path.as_str() == excluded_ac_path {
                continue;
            }
            if ac.is_primary || ac.default4 || ac.default6 {
                for dev in &ac.devices {
                    out.insert(dev.as_str().to_owned());
                }
            }
        }
        out
    }

    /// Returns `true` if `settings_path` is referenced by ANY primary/default active connection
    /// OTHER than `excluded_ac_path`.
    pub(super) fn is_settings_path_protected_by_other(
        &self,
        settings_path: &str,
        excluded_ac_path: &str,
    ) -> bool {
        self.active_details.iter().any(|ac| {
            ac.path.as_str() != excluded_ac_path
                && (ac.is_primary || ac.default4 || ac.default6)
                && ac
                    .connection_path
                    .as_ref()
                    .is_some_and(|p| p.as_str() == settings_path)
        })
    }
}

#[cfg(test)]
pub(super) use crate::wifi::linux::guard::select_leftover_active_connections;

pub(super) async fn build_manager_snapshot_with<F, Fut>(
    props: &HashMap<String, OwnedVariant>,
    fallback_devices: Vec<OwnedObjectPath>,
    mut read_active_conn_props: F,
) -> WifiResult<ManagerSnapshot>
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = WifiResult<HashMap<String, OwnedVariant>>>,
{
    let mut devices = prop_object_paths(props, "Devices");
    if devices.is_empty() {
        devices = fallback_devices;
    }

    let primary_connection = prop_object_path(props, "PrimaryConnection")
        .filter(|p| is_valid_object_path(Some(p.as_str())));
    let active_connections = prop_object_paths(props, "ActiveConnections");
    let wireless_enabled = prop_bool(props, "WirelessEnabled").unwrap_or(true);
    let wireless_hw_enabled = prop_bool(props, "WirelessHardwareEnabled").unwrap_or(true);

    let mut active_details = Vec::new();
    let mut protected_device_paths = HashSet::new();
    let mut protected_settings_paths = HashSet::new();
    let mut inspected = HashSet::new();

    for path in primary_connection.iter().chain(active_connections.iter()) {
        if !is_valid_object_path(Some(path.as_str())) || !inspected.insert(path.as_str().to_owned())
        {
            continue;
        }
        let is_primary = primary_connection
            .as_ref()
            .is_some_and(|p| p.as_str() == path.as_str());
        // Fail-closed: if PrimaryConnection or ANY ActiveConnection cannot be inspected, abort
        // the entire operation rather than risking an incomplete primary-uplink protection set.
        let ac_props = match read_active_conn_props(path.as_str().to_owned()).await {
            Ok(props) => props,
            Err(err) => {
                if is_primary {
                    agent_warn!(
                        "wifi",
                        "读取 NetworkManager 主连接属性失败，已中止操作以保护主上行 path={} reason={err}",
                        path.as_str()
                    );
                } else {
                    agent_warn!(
                        "wifi",
                        "读取 NetworkManager 活动连接属性失败，按失败即拒绝原则中止操作 path={} reason={err}",
                        path.as_str()
                    );
                }
                return Err(err);
            }
        };

        // Missing or non-boolean Default/Default6 is treated as protected (fail-closed).
        let default4 = prop_bool(&ac_props, "Default").unwrap_or(true);
        let default6 = prop_bool(&ac_props, "Default6").unwrap_or(true);
        let ac_devices = match ac_props.get("Devices") {
            Some(val) => Vec::<OwnedObjectPath>::try_from(val.clone()).map_err(|err| {
                WifiError::Io(format!(
                    "解析 NetworkManager 活动连接设备列表失败 ({})：{err}",
                    path.as_str()
                ))
            })?,
            None => {
                return Err(WifiError::Io(format!(
                    "NetworkManager 活动连接缺少 Devices 属性 ({})",
                    path.as_str()
                )));
            }
        };
        let connection_path = prop_object_path(&ac_props, "Connection")
            .filter(|p| is_valid_object_path(Some(p.as_str())));
        let id = prop_str(&ac_props, "Id");
        let uuid = prop_str(&ac_props, "Uuid");

        if is_primary || default4 || default6 {
            for dev_path in &ac_devices {
                protected_device_paths.insert(dev_path.as_str().to_owned());
            }
            if let Some(ref settings_path) = connection_path {
                protected_settings_paths.insert(settings_path.as_str().to_owned());
            }
        }
        active_details.push(ActiveConnectionSnapshot {
            path: path.clone(),
            id,
            uuid,
            connection_path,
            devices: ac_devices,
            is_primary,
            default4,
            default6,
        });
    }

    Ok(ManagerSnapshot {
        devices,
        primary_connection,
        active_details,
        global_wifi_enabled: wireless_enabled && wireless_hw_enabled,
        protected_device_paths,
        protected_settings_paths,
    })
}

impl LinuxWifiDirectBackend {
    fn is_tracked_agent_active(
        &self,
        snapshot: &ManagerSnapshot,
        nic_id: &str,
        active_conn: Option<&OwnedObjectPath>,
    ) -> bool {
        let Some(ac_path) = active_conn else {
            return false;
        };
        let tracked = self
            .tracked
            .lock()
            .expect("wifi tracked lock poisoned")
            .get(nic_id)
            .cloned();
        let Some(entry) = tracked else {
            return false;
        };
        snapshot
            .active_details
            .iter()
            .find(|ac| ac.path == *ac_path)
            .is_some_and(|ac| ac.matches_tracked(&entry))
    }

    pub(super) async fn fetch_manager_snapshot(&self) -> WifiResult<ManagerSnapshot> {
        let client = self.client.as_ref();
        let props = client
            .get_all_props(NM_OBJECT_PATH, NM_IFACE_MANAGER)
            .await?;

        let fallback_devices = if prop_object_paths(&props, "Devices").is_empty() {
            client.get_devices().await.unwrap_or_default()
        } else {
            Vec::new()
        };

        build_manager_snapshot_with(&props, fallback_devices, |path| async move {
            client.get_all_props(&path, NM_IFACE_ACTIVE_CONN).await
        })
        .await
    }

    pub(super) async fn resolve_wifi_device_with_snapshot(
        &self,
        nic_id: &str,
        uplink_hint: Option<&UplinkHint>,
    ) -> WifiResult<(
        ManagerSnapshot,
        PrimaryUplinkKind,
        Option<ResolvedWifiDevice>,
    )> {
        let client = self.client.as_ref();
        let snapshot = self.fetch_manager_snapshot().await?;
        let live_routes = client
            .query_live_route_snapshot(uplink_hint.cloned())
            .await?;
        let effective_hint = enrich_hint_with_live_routes(uplink_hint, &live_routes);
        let mut summaries = Vec::with_capacity(snapshot.devices.len());
        let mut matched_dev = None;

        for dev_path in &snapshot.devices {
            let props = match client
                .get_all_props(dev_path.as_str(), NM_IFACE_DEVICE)
                .await
            {
                Ok(props) => props,
                Err(err) => {
                    if snapshot.protected_device_paths.contains(dev_path.as_str()) {
                        return Err(err);
                    }
                    continue;
                }
            };
            let device_type = prop_u32(&props, "DeviceType").unwrap_or(0);
            let interface = prop_str(&props, "Interface")
                .or_else(|| prop_str(&props, "IpInterface"))
                .unwrap_or_default();
            let ip_interface = prop_str(&props, "IpInterface")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| interface.clone());
            let if_index = client
                .if_nametoindex(&ip_interface)
                .or_else(|| client.if_nametoindex(&interface));
            let nm_state = prop_u32(&props, "State").unwrap_or(0);
            let real = prop_bool(&props, "Real").unwrap_or(true);
            let ip4_config = prop_object_path(&props, "Ip4Config")
                .filter(|p| is_valid_object_path(Some(p.as_str())));
            let ip6_config = prop_object_path(&props, "Ip6Config")
                .filter(|p| is_valid_object_path(Some(p.as_str())));
            // Fail-closed: if the device has an active IP4Config object, failing to read its IPv4
            // addresses must abort rather than silently missing an `uplink_hint` IP match.
            let ipv4_addrs = match ip4_config.as_ref() {
                Some(path) => try_read_ip4_config(client, path.as_str()).await?.0,
                None => Vec::new(),
            };

            let sysfs_evidence = lookup_sysfs_evidence(&live_routes, &ip_interface, &interface);

            summaries.push(LinuxDeviceSummary {
                path: dev_path.as_str().to_owned(),
                device_type,
                interface: interface.clone(),
                if_index,
                nm_state,
                real,
                ipv4_addrs: ipv4_addrs.clone(),
                sysfs_evidence,
            });

            if matched_dev.is_none()
                && device_type == NM_DEVICE_TYPE_WIFI
                && (interface.eq_ignore_ascii_case(nic_id)
                    || ip_interface.eq_ignore_ascii_case(nic_id))
            {
                let active_connection = prop_object_path(&props, "ActiveConnection")
                    .filter(|p| is_valid_object_path(Some(p.as_str())));
                let dhcp4_config = prop_object_path(&props, "Dhcp4Config")
                    .filter(|p| is_valid_object_path(Some(p.as_str())));
                let is_agent_active =
                    self.is_tracked_agent_active(&snapshot, &interface, active_connection.as_ref());
                let is_primary_uplink = device_is_primary_uplink(
                    dev_path.as_str(),
                    &interface,
                    if_index,
                    &ipv4_addrs,
                    is_agent_active,
                    &snapshot.protected_device_paths,
                    effective_hint.as_ref(),
                );
                matched_dev = Some(ResolvedWifiDevice {
                    path: dev_path.clone(),
                    interface,
                    ip_interface,
                    if_index,
                    managed: prop_bool(&props, "Managed").unwrap_or(true),
                    nm_state,
                    active_connection,
                    ip4_config,
                    ip6_config,
                    dhcp4_config,
                    ipv4_addrs,
                    is_primary_uplink,
                    global_wifi_enabled: snapshot.global_wifi_enabled,
                });
            }
        }

        let primary_uplink = classify_linux_primary_uplink_with_routes(
            &snapshot,
            &summaries,
            uplink_hint,
            Some(&live_routes),
        );
        Ok((snapshot, primary_uplink, matched_dev))
    }

    pub(super) async fn resolve_wifi_device(
        &self,
        nic_id: &str,
        uplink_hint: Option<&UplinkHint>,
    ) -> WifiResult<ResolvedWifiDevice> {
        let (_, _, dev) = self
            .resolve_wifi_device_with_snapshot(nic_id, uplink_hint)
            .await?;
        dev.ok_or_else(|| WifiError::NicNotFound(nic_id.to_owned()))
    }

    /// Inspects a set of NM device object paths against `uplink_hint` (fail-closed) and returns
    /// any device paths that match the primary uplink hint.
    pub(super) async fn find_hint_protected_device_paths(
        &self,
        snapshot: &ManagerSnapshot,
        dev_paths: &[OwnedObjectPath],
        uplink_hint: &UplinkHint,
    ) -> WifiResult<HashSet<String>> {
        let client = self.client.as_ref();
        let mut extra = HashSet::new();
        for dev_path in dev_paths {
            let props = client
                .get_all_props(dev_path.as_str(), NM_IFACE_DEVICE)
                .await?;
            let interface = prop_str(&props, "Interface")
                .or_else(|| prop_str(&props, "IpInterface"))
                .unwrap_or_default();
            let ip_interface = prop_str(&props, "IpInterface")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| interface.clone());
            let if_index = client
                .if_nametoindex(&ip_interface)
                .or_else(|| client.if_nametoindex(&interface));
            let ip4_path = prop_object_path(&props, "Ip4Config")
                .filter(|p| is_valid_object_path(Some(p.as_str())));
            let ipv4_addrs = match ip4_path.as_ref() {
                Some(path) => try_read_ip4_config(client, path.as_str()).await?.0,
                None => Vec::new(),
            };
            if device_is_primary_uplink(
                dev_path.as_str(),
                &interface,
                if_index,
                &ipv4_addrs,
                false,
                &snapshot.protected_device_paths,
                Some(uplink_hint),
            ) {
                extra.insert(dev_path.as_str().to_owned());
            }
        }
        Ok(extra)
    }

    pub(super) async fn inspect_host_impl(
        &self,
        uplink_hint: UplinkHint,
    ) -> WifiResult<WifiHostSnapshot> {
        self.uplink_hint_cache.replace(&uplink_hint);
        let client = self.client.as_ref();
        let snapshot = self.fetch_manager_snapshot().await?;
        let live_routes = client
            .query_live_route_snapshot(Some(uplink_hint.clone()))
            .await?;
        let effective_hint = enrich_hint_with_live_routes(Some(&uplink_hint), &live_routes);
        let mut summaries = Vec::with_capacity(snapshot.devices.len());
        let mut out = Vec::new();

        for dev_path in &snapshot.devices {
            let props = match client
                .get_all_props(dev_path.as_str(), NM_IFACE_DEVICE)
                .await
            {
                Ok(props) => props,
                Err(err) => {
                    if snapshot.protected_device_paths.contains(dev_path.as_str()) {
                        return Err(err);
                    }
                    continue;
                }
            };
            let device_type = prop_u32(&props, "DeviceType").unwrap_or(0);
            let interface = prop_str(&props, "Interface")
                .or_else(|| prop_str(&props, "IpInterface"))
                .unwrap_or_default();
            let ip_interface = prop_str(&props, "IpInterface")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| interface.clone());
            let real = prop_bool(&props, "Real").unwrap_or(true);
            let managed = prop_bool(&props, "Managed").unwrap_or(true);
            let nm_state = prop_u32(&props, "State").unwrap_or(0);
            let if_index = client
                .if_nametoindex(&ip_interface)
                .or_else(|| client.if_nametoindex(&interface));
            let ip4_path = prop_object_path(&props, "Ip4Config")
                .filter(|p| is_valid_object_path(Some(p.as_str())));
            let ipv4_addrs = match ip4_path.as_ref() {
                Some(path) => try_read_ip4_config(client, path.as_str()).await?.0,
                None => Vec::new(),
            };

            let sysfs_evidence = lookup_sysfs_evidence(&live_routes, &ip_interface, &interface);
            summaries.push(LinuxDeviceSummary {
                path: dev_path.as_str().to_owned(),
                device_type,
                interface: interface.clone(),
                if_index,
                nm_state,
                real,
                ipv4_addrs: ipv4_addrs.clone(),
                sysfs_evidence,
            });

            if device_type != NM_DEVICE_TYPE_WIFI || interface.is_empty() {
                continue;
            }
            let driver = prop_str(&props, "Driver").unwrap_or_default();
            let display_name = if driver.is_empty() {
                interface.clone()
            } else {
                format!("{interface} ({driver})")
            };
            let is_physical_wifi = real && !is_virtual_wifi_name(&display_name);

            let wireless_props = client
                .get_all_props(dev_path.as_str(), NM_IFACE_DEVICE_WIRELESS)
                .await
                .unwrap_or_default();
            let mac_address = prop_str(&wireless_props, "PermHwAddress")
                .or_else(|| prop_str(&wireless_props, "HwAddress"))
                .or_else(|| prop_str(&props, "HwAddress"))
                .and_then(|raw| normalize_mac_str(&raw));

            let active_ap = prop_object_path(&wireless_props, "ActiveAccessPoint")
                .filter(|p| is_valid_object_path(Some(p.as_str())));
            let current_ssid = match active_ap {
                Some(ap_path) => read_ap_ssid(client, ap_path.as_str()).await,
                None => None,
            };

            let active_connection = prop_object_path(&props, "ActiveConnection")
                .filter(|p| is_valid_object_path(Some(p.as_str())));
            let is_agent_active =
                self.is_tracked_agent_active(&snapshot, &interface, active_connection.as_ref());

            let (link_state, powered) =
                map_device_state(nm_state, managed, snapshot.global_wifi_enabled);
            let (is_primary_uplink, role) = classify_linux_wifi_device(
                &snapshot,
                dev_path.as_str(),
                &interface,
                if_index,
                &ipv4_addrs,
                is_physical_wifi,
                powered,
                link_state,
                is_agent_active,
                effective_hint.as_ref(),
            );

            out.push(WifiInterfaceInfo {
                nic_id: interface,
                display_name,
                if_index,
                mac_address,
                is_physical_wifi,
                powered,
                is_primary_uplink,
                link_state,
                current_ssid,
                ipv4_addrs,
                role,
            });
        }

        out.sort_by(|a, b| a.nic_id.cmp(&b.nic_id));
        let primary_uplink = classify_linux_primary_uplink_with_routes(
            &snapshot,
            &summaries,
            Some(&uplink_hint),
            Some(&live_routes),
        );
        Ok(WifiHostSnapshot {
            primary_uplink,
            interfaces: out,
        })
    }

    pub(super) async fn scan_impl(
        &self,
        nic_id: &str,
        timeout: Duration,
        permit: &WifiPermitLease,
    ) -> WifiResult<Vec<ScannedWifiAp>> {
        permit.check()?;
        let effective_hint = self.effective_uplink_hint(None);
        let client = self.client.as_ref();
        let (snapshot, primary_uplink, dev) = self
            .resolve_wifi_device_with_snapshot(nic_id, effective_hint.as_ref())
            .await?;
        let dev = dev.ok_or_else(|| WifiError::NicNotFound(nic_id.to_owned()))?;
        guard_linux_scan(&snapshot, &dev, primary_uplink, effective_hint.as_ref())?;
        let (_, powered) = map_device_state(dev.nm_state, dev.managed, dev.global_wifi_enabled);
        if !powered {
            return Err(WifiError::Io("无线网卡当前不可用或未启用".into()));
        }

        let initial_last_scan = client
            .get_prop(dev.path.as_str(), NM_IFACE_DEVICE_WIRELESS, "LastScan")
            .await
            .ok()
            .and_then(|v| i64::try_from(v).ok())
            .unwrap_or(-2);

        permit.check()?;
        let should_wait = client.request_scan(dev.path.as_str()).await?;
        if should_wait {
            client
                .wait_scan_completed(dev.path.as_str(), initial_last_scan, timeout, permit)
                .await?;
        }

        permit.check()?;
        let ap_paths = client.get_all_access_points(dev.path.as_str()).await?;
        let mut aps = Vec::with_capacity(ap_paths.len());
        for ap_path in ap_paths {
            permit.check()?;
            if let Ok(ap_props) = client
                .get_all_props(ap_path.as_str(), NM_IFACE_ACCESS_POINT)
                .await
                && let Some(ap) = parse_scanned_ap(&ap_props)
            {
                aps.push(ap);
            }
        }
        permit.check()?;
        Ok(deduplicate_and_sort_aps(aps))
    }
}
