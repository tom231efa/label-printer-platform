//! Simulated NetworkManager D-Bus server (`SimNmDbus`) implementing `NmDbusClient` so
//! `LinuxWifiDirectBackend` production paths run end-to-end offline in unit and state-machine
//! tests without touching real OS networking.

use super::super::{
    dbus_client::{NmActivationSignal, NmDbusClient, NmSignalStream},
    net::{
        LinuxDefaultRoute, LinuxLiveRouteSnapshot, LinuxPeerRouteOutcome, LinuxSysfsNicEvidence,
    },
    nm::{
        NM_ACTIVE_CONNECTION_STATE_ACTIVATED, NM_DEVICE_STATE_ACTIVATED,
        NM_DEVICE_STATE_DISCONNECTED, NM_DEVICE_TYPE_ETHERNET, NM_DEVICE_TYPE_WIFI,
        NM_IFACE_ACCESS_POINT, NM_IFACE_ACTIVE_CONN, NM_IFACE_DEVICE, NM_IFACE_DEVICE_WIRELESS,
        NM_IFACE_IP4_CONFIG, NM_IFACE_IP6_CONFIG, NM_IFACE_MANAGER, NM_IFACE_SETTINGS_CONN,
        NM_OBJECT_PATH, NM_SETTINGS_CONNECTION_FLAG_VOLATILE, NmConnectionSettings, NmOptionMap,
        prop_str,
    },
    test_owned_variant as ov,
};
use crate::wifi::{UplinkHint, WifiError, WifiFuture, WifiResult, permit::WifiPermitLease};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::Duration,
};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

fn op(s: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(s).unwrap()
}

struct EmptySignalStream;
impl NmSignalStream for EmptySignalStream {
    fn next_signal(&mut self) -> WifiFuture<'_, Option<NmActivationSignal>> {
        Box::pin(async { std::future::pending().await })
    }
}

#[derive(Debug, Clone)]
pub(super) struct SimActiveConn {
    pub(super) settings_path: String,
    pub(super) id: String,
    pub(super) uuid: String,
    pub(super) dev_path: String,
    pub(super) default4: bool,
    pub(super) default6: bool,
    pub(super) ip4_path: String,
    pub(super) ip6_path: String,
}

#[derive(Debug, Clone)]
pub(super) struct SimSettingsProfile {
    pub(super) id: String,
    pub(super) unsaved: bool,
    pub(super) flags: u32,
    pub(super) filename: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SimConnectFault {
    None,
    MissingDnsProps,
    LeakedDefault4,
    LeakedIp4DefaultRoute,
}

pub(super) struct SimNmState {
    pub(super) next_id: u64,
    pub(super) connect_fault: SimConnectFault,
    pub(super) wlan1_ac: Option<String>,
    pub(super) active_conns: BTreeMap<String, SimActiveConn>,
    pub(super) settings: BTreeMap<String, SimSettingsProfile>,
    pub(super) ip4_props: BTreeMap<String, HashMap<String, OwnedVariant>>,
    pub(super) deactivated: Vec<String>,
    pub(super) deleted_settings: Vec<String>,
}

pub(super) struct SimNmDbus {
    pub(super) state: Mutex<SimNmState>,
}

impl SimNmDbus {
    pub(super) fn wired_with_secondary() -> Arc<Self> {
        let mut active_conns = BTreeMap::new();
        active_conns.insert(
            "/org/freedesktop/NetworkManager/ActiveConnection/1".into(),
            SimActiveConn {
                settings_path: "/org/freedesktop/NetworkManager/Settings/1".into(),
                id: "Wired-Eth0".into(),
                uuid: "uuid-eth0".into(),
                dev_path: "/org/freedesktop/NetworkManager/Devices/1".into(),
                default4: true,
                default6: false,
                ip4_path: "/org/freedesktop/NetworkManager/IP4Config/1".into(),
                ip6_path: "/".into(),
            },
        );
        let mut settings = BTreeMap::new();
        settings.insert(
            "/org/freedesktop/NetworkManager/Settings/1".into(),
            SimSettingsProfile {
                id: "Wired-Eth0".into(),
                unsaved: false,
                flags: 0,
                filename: "/etc/NetworkManager/system-connections/wired.nmconnection".into(),
            },
        );
        let mut eth_addr: HashMap<String, OwnedVariant> = HashMap::new();
        eth_addr.insert(
            "address".into(),
            ov(Variant::from("203.0.113.10".to_owned())),
        );
        eth_addr.insert("prefix".into(), OwnedVariant::from(24u32));
        let mut eth_ip4 = HashMap::new();
        eth_ip4.insert("AddressData".into(), ov(Variant::from(vec![eth_addr])));
        let mut ip4_props = BTreeMap::new();
        ip4_props.insert(
            "/org/freedesktop/NetworkManager/IP4Config/1".into(),
            eth_ip4,
        );

        Arc::new(Self {
            state: Mutex::new(SimNmState {
                next_id: 10,
                connect_fault: SimConnectFault::None,
                wlan1_ac: None,
                active_conns,
                settings,
                ip4_props,
                deactivated: Vec::new(),
                deleted_settings: Vec::new(),
            }),
        })
    }

    pub(super) fn set_fault(&self, fault: SimConnectFault) {
        self.state.lock().unwrap().connect_fault = fault;
    }

    pub(super) fn inject_persistent_prefixed_profile_on_wlan1(&self) -> (String, String) {
        let mut st = self.state.lock().unwrap();
        let sp = "/org/freedesktop/NetworkManager/Settings/88".to_owned();
        let ac = "/org/freedesktop/NetworkManager/ActiveConnection/88".to_owned();
        st.settings.insert(
            sp.clone(),
            SimSettingsProfile {
                id: "lp-agent-wd-user-saved".into(),
                unsaved: false,
                flags: 0,
                filename:
                    "/etc/NetworkManager/system-connections/lp-agent-wd-user-saved.nmconnection"
                        .into(),
            },
        );
        st.active_conns.insert(
            ac.clone(),
            SimActiveConn {
                settings_path: sp.clone(),
                id: "lp-agent-wd-user-saved".into(),
                uuid: "uuid-user-saved-88".into(),
                dev_path: "/org/freedesktop/NetworkManager/Devices/2".into(),
                default4: false,
                default6: false,
                ip4_path: "/".into(),
                ip6_path: "/".into(),
            },
        );
        st.wlan1_ac = Some(ac.clone());
        (ac, sp)
    }

    pub(super) fn deactivated(&self) -> Vec<String> {
        self.state.lock().unwrap().deactivated.clone()
    }

    pub(super) fn deleted_settings(&self) -> Vec<String> {
        self.state.lock().unwrap().deleted_settings.clone()
    }
}

impl NmDbusClient for SimNmDbus {
    fn get_all_props<'a>(
        &'a self,
        path: &'a str,
        iface: &'a str,
    ) -> WifiFuture<'a, WifiResult<HashMap<String, OwnedVariant>>> {
        let path = path.to_owned();
        let iface = iface.to_owned();
        Box::pin(async move {
            let st = self.state.lock().unwrap();
            let mut m = HashMap::new();
            match iface.as_str() {
                NM_IFACE_MANAGER if path == NM_OBJECT_PATH => {
                    m.insert(
                        "PrimaryConnection".into(),
                        ov(Variant::from(op(
                            "/org/freedesktop/NetworkManager/ActiveConnection/1",
                        ))),
                    );
                    m.insert(
                        "ActiveConnections".into(),
                        ov(Variant::from(
                            st.active_conns.keys().map(|k| op(k)).collect::<Vec<_>>(),
                        )),
                    );
                    m.insert(
                        "Devices".into(),
                        ov(Variant::from(vec![
                            op("/org/freedesktop/NetworkManager/Devices/1"),
                            op("/org/freedesktop/NetworkManager/Devices/2"),
                        ])),
                    );
                    m.insert("WirelessEnabled".into(), OwnedVariant::from(true));
                    m.insert("WirelessHardwareEnabled".into(), OwnedVariant::from(true));
                    Ok(m)
                }
                NM_IFACE_DEVICE if path == "/org/freedesktop/NetworkManager/Devices/1" => {
                    m.insert(
                        "DeviceType".into(),
                        OwnedVariant::from(NM_DEVICE_TYPE_ETHERNET),
                    );
                    m.insert("Interface".into(), ov(Variant::from("eth0".to_owned())));
                    m.insert("IpInterface".into(), ov(Variant::from("eth0".to_owned())));
                    m.insert("Managed".into(), OwnedVariant::from(true));
                    m.insert("Real".into(), OwnedVariant::from(true));
                    m.insert(
                        "State".into(),
                        OwnedVariant::from(NM_DEVICE_STATE_ACTIVATED),
                    );
                    m.insert(
                        "Ip4Config".into(),
                        ov(Variant::from(op(
                            "/org/freedesktop/NetworkManager/IP4Config/1",
                        ))),
                    );
                    Ok(m)
                }
                NM_IFACE_DEVICE if path == "/org/freedesktop/NetworkManager/Devices/2" => {
                    m.insert("DeviceType".into(), OwnedVariant::from(NM_DEVICE_TYPE_WIFI));
                    m.insert("Interface".into(), ov(Variant::from("wlan1".to_owned())));
                    m.insert("IpInterface".into(), ov(Variant::from("wlan1".to_owned())));
                    m.insert("Managed".into(), OwnedVariant::from(true));
                    m.insert("Real".into(), OwnedVariant::from(true));
                    let (dev_state, ac_path, ip4_path, ip6_path) = match st.wlan1_ac.as_deref() {
                        Some(ac_key) => {
                            let ac = st.active_conns.get(ac_key);
                            (
                                NM_DEVICE_STATE_ACTIVATED,
                                ac_key.to_owned(),
                                ac.map(|a| a.ip4_path.clone()).unwrap_or_else(|| "/".into()),
                                ac.map(|a| a.ip6_path.clone()).unwrap_or_else(|| "/".into()),
                            )
                        }
                        None => (
                            NM_DEVICE_STATE_DISCONNECTED,
                            "/".to_owned(),
                            "/".to_owned(),
                            "/".to_owned(),
                        ),
                    };
                    m.insert("State".into(), OwnedVariant::from(dev_state));
                    m.insert("ActiveConnection".into(), ov(Variant::from(op(&ac_path))));
                    m.insert("Ip4Config".into(), ov(Variant::from(op(&ip4_path))));
                    m.insert("Ip6Config".into(), ov(Variant::from(op(&ip6_path))));
                    m.insert("Dhcp4Config".into(), ov(Variant::from(op("/"))));
                    Ok(m)
                }
                NM_IFACE_DEVICE_WIRELESS => {
                    m.insert("ActiveAccessPoint".into(), ov(Variant::from(op("/"))));
                    Ok(m)
                }
                NM_IFACE_ACTIVE_CONN => {
                    let Some(ac) = st.active_conns.get(&path) else {
                        return Err(WifiError::Io(format!("UnknownObject {path}")));
                    };
                    m.insert("Id".into(), ov(Variant::from(ac.id.clone())));
                    m.insert("Uuid".into(), ov(Variant::from(ac.uuid.clone())));
                    m.insert(
                        "Connection".into(),
                        ov(Variant::from(op(&ac.settings_path))),
                    );
                    m.insert("Devices".into(), ov(Variant::from(vec![op(&ac.dev_path)])));
                    m.insert("Default".into(), OwnedVariant::from(ac.default4));
                    m.insert("Default6".into(), OwnedVariant::from(ac.default6));
                    m.insert(
                        "State".into(),
                        OwnedVariant::from(NM_ACTIVE_CONNECTION_STATE_ACTIVATED),
                    );
                    m.insert("Ip4Config".into(), ov(Variant::from(op(&ac.ip4_path))));
                    m.insert("Ip6Config".into(), ov(Variant::from(op(&ac.ip6_path))));
                    m.insert("Dhcp4Config".into(), ov(Variant::from(op("/"))));
                    Ok(m)
                }
                NM_IFACE_IP4_CONFIG => st
                    .ip4_props
                    .get(&path)
                    .cloned()
                    .ok_or_else(|| WifiError::Io(format!("UnknownObject {path}"))),
                NM_IFACE_IP6_CONFIG => Ok(m),
                NM_IFACE_SETTINGS_CONN => {
                    let Some(sp) = st.settings.get(&path) else {
                        return Err(WifiError::Io(format!("UnknownObject {path}")));
                    };
                    m.insert("Unsaved".into(), OwnedVariant::from(sp.unsaved));
                    m.insert("Flags".into(), OwnedVariant::from(sp.flags));
                    m.insert("Filename".into(), ov(Variant::from(sp.filename.clone())));
                    Ok(m)
                }
                NM_IFACE_ACCESS_POINT => Ok(m),
                _ => Err(WifiError::Io(format!("unsupported iface {iface}"))),
            }
        })
    }

    fn get_prop<'a>(
        &'a self,
        path: &'a str,
        iface: &'a str,
        prop: &'a str,
    ) -> WifiFuture<'a, WifiResult<OwnedVariant>> {
        let prop = prop.to_owned();
        Box::pin(async move {
            let all = self.get_all_props(path, iface).await?;
            all.get(&prop)
                .cloned()
                .ok_or_else(|| WifiError::Io(format!("missing prop {prop} on {path}")))
        })
    }

    fn get_devices(&self) -> WifiFuture<'_, WifiResult<Vec<OwnedObjectPath>>> {
        Box::pin(async {
            Ok(vec![
                op("/org/freedesktop/NetworkManager/Devices/1"),
                op("/org/freedesktop/NetworkManager/Devices/2"),
            ])
        })
    }

    fn list_settings_connections(&self) -> WifiFuture<'_, WifiResult<Vec<OwnedObjectPath>>> {
        Box::pin(async move {
            Ok(self
                .state
                .lock()
                .unwrap()
                .settings
                .keys()
                .map(|k| op(k))
                .collect())
        })
    }

    fn get_connection_settings<'a>(
        &'a self,
        settings_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<NmConnectionSettings>> {
        let path = settings_path.to_owned();
        Box::pin(async move {
            let st = self.state.lock().unwrap();
            let Some(sp) = st.settings.get(&path) else {
                return Err(WifiError::Io(format!("UnknownObject {path}")));
            };
            let mut conn = HashMap::new();
            conn.insert("id".into(), ov(Variant::from(sp.id.clone())));
            let mut root = HashMap::new();
            root.insert("connection".into(), conn);
            Ok(root)
        })
    }

    fn request_scan<'a>(&'a self, _dev_path: &'a str) -> WifiFuture<'a, WifiResult<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn wait_scan_completed<'a>(
        &'a self,
        _dev_path: &'a str,
        _initial_last_scan: i64,
        _timeout: Duration,
        _permit: &'a WifiPermitLease,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async { Ok(()) })
    }

    fn get_all_access_points<'a>(
        &'a self,
        _dev_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<Vec<OwnedObjectPath>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn subscribe_device_state_changed<'a>(
        &'a self,
        _dev_path: &'a str,
        _ssid_hint: &'a str,
    ) -> WifiFuture<'a, WifiResult<Box<dyn NmSignalStream>>> {
        Box::pin(async { Ok(Box::new(EmptySignalStream) as Box<dyn NmSignalStream>) })
    }

    fn subscribe_active_conn_state_changed<'a>(
        &'a self,
        _active_conn_path: &'a str,
    ) -> WifiFuture<'a, Option<Box<dyn NmSignalStream>>> {
        Box::pin(async { None })
    }

    fn add_and_activate_connection2<'a>(
        &'a self,
        settings: NmConnectionSettings,
        dev_path: &'a str,
        _options: NmOptionMap,
        _ssid_hint: &'a str,
    ) -> WifiFuture<'a, WifiResult<(OwnedObjectPath, OwnedObjectPath)>> {
        let dev_path = dev_path.to_owned();
        Box::pin(async move {
            let mut st = self.state.lock().unwrap();
            let seq = st.next_id;
            st.next_id += 1;
            let conn_sec = settings.get("connection").unwrap();
            let id = prop_str(conn_sec, "id").unwrap();
            let uuid = prop_str(conn_sec, "uuid").unwrap();
            let sp = format!("/org/freedesktop/NetworkManager/Settings/{seq}");
            let ac = format!("/org/freedesktop/NetworkManager/ActiveConnection/{seq}");
            let ip4 = format!("/org/freedesktop/NetworkManager/IP4Config/{seq}");

            let mut addr_entry: HashMap<String, OwnedVariant> = HashMap::new();
            addr_entry.insert(
                "address".into(),
                ov(Variant::from("198.51.100.20".to_owned())),
            );
            addr_entry.insert("prefix".into(), OwnedVariant::from(24u32));
            let mut ip4_map = HashMap::new();
            ip4_map.insert("AddressData".into(), ov(Variant::from(vec![addr_entry])));
            ip4_map.insert(
                "Gateway".into(),
                ov(Variant::from("198.51.100.1".to_owned())),
            );
            match st.connect_fault {
                SimConnectFault::None | SimConnectFault::LeakedDefault4 => {
                    ip4_map.insert(
                        "NameserverData".into(),
                        ov(Variant::from(Vec::<HashMap<String, OwnedVariant>>::new())),
                    );
                    ip4_map.insert(
                        "RouteData".into(),
                        ov(Variant::from(Vec::<HashMap<String, OwnedVariant>>::new())),
                    );
                }
                SimConnectFault::MissingDnsProps => {
                    ip4_map.insert(
                        "RouteData".into(),
                        ov(Variant::from(Vec::<HashMap<String, OwnedVariant>>::new())),
                    );
                }
                SimConnectFault::LeakedIp4DefaultRoute => {
                    ip4_map.insert(
                        "NameserverData".into(),
                        ov(Variant::from(Vec::<HashMap<String, OwnedVariant>>::new())),
                    );
                    let mut r: HashMap<String, OwnedVariant> = HashMap::new();
                    r.insert("dest".into(), ov(Variant::from("0.0.0.0".to_owned())));
                    r.insert("prefix".into(), OwnedVariant::from(0u32));
                    ip4_map.insert("RouteData".into(), ov(Variant::from(vec![r])));
                }
            }
            st.ip4_props.insert(ip4.clone(), ip4_map);
            st.settings.insert(
                sp.clone(),
                SimSettingsProfile {
                    id: id.clone(),
                    unsaved: true,
                    flags: NM_SETTINGS_CONNECTION_FLAG_VOLATILE,
                    filename: String::new(),
                },
            );
            let leaked_d4 = st.connect_fault == SimConnectFault::LeakedDefault4;
            st.active_conns.insert(
                ac.clone(),
                SimActiveConn {
                    settings_path: sp.clone(),
                    id,
                    uuid,
                    dev_path,
                    default4: leaked_d4,
                    default6: false,
                    ip4_path: ip4,
                    ip6_path: "/".into(),
                },
            );
            st.wlan1_ac = Some(ac.clone());
            Ok((op(&sp), op(&ac)))
        })
    }

    fn deactivate_connection<'a>(
        &'a self,
        active_conn_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<()>> {
        let path = active_conn_path.to_owned();
        Box::pin(async move {
            let mut st = self.state.lock().unwrap();
            st.deactivated.push(path.clone());
            st.active_conns.remove(&path);
            if st.wlan1_ac.as_deref() == Some(path.as_str()) {
                st.wlan1_ac = None;
            }
            Ok(())
        })
    }

    fn delete_settings_connection<'a>(
        &'a self,
        settings_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<()>> {
        let path = settings_path.to_owned();
        Box::pin(async move {
            let mut st = self.state.lock().unwrap();
            st.deleted_settings.push(path.clone());
            st.settings.remove(&path);
            Ok(())
        })
    }

    fn query_live_route_snapshot(
        &self,
        _uplink_hint: Option<UplinkHint>,
    ) -> WifiFuture<'_, WifiResult<LinuxLiveRouteSnapshot>> {
        Box::pin(async move {
            let mut sysfs_by_if = HashMap::new();
            sysfs_by_if.insert(
                "eth0".into(),
                LinuxSysfsNicEvidence::proven_wired_for_tests("eth0"),
            );
            Ok(LinuxLiveRouteSnapshot {
                peer_routes: vec![LinuxPeerRouteOutcome::Interface {
                    if_index: 2,
                    if_name: Some("eth0".into()),
                }],
                default_routes: vec![LinuxDefaultRoute {
                    family_v6: false,
                    if_index: 2,
                    if_name: Some("eth0".into()),
                    metric: 100,
                    table: 254,
                }],
                sysfs_by_if,
            })
        })
    }

    fn if_nametoindex(&self, if_name: &str) -> Option<u32> {
        match if_name {
            "eth0" => Some(2),
            "wlan1" => Some(12),
            _ => None,
        }
    }
}
