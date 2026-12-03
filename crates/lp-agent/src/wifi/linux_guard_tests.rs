use super::{
    LinuxWifiDirectBackend, TrackedNmConnection,
    dbus::ResolvedWifiDevice,
    guard::{
        LinuxDeviceSummary, classify_linux_primary_uplink, classify_linux_wifi_device,
        guard_linux_connect, guard_linux_recover, guard_linux_scan, plan_linux_disconnect,
    },
    net::LinuxSysfsNicEvidence,
    nm::{
        NM_DEVICE_STATE_ACTIVATED, NM_DEVICE_STATE_DISCONNECTED, NM_DEVICE_TYPE_ETHERNET,
        NM_DEVICE_TYPE_MODEM, NM_DEVICE_TYPE_WIFI,
    },
    scan::{build_manager_snapshot_with, select_leftover_active_connections},
    test_owned_variant as ov,
};
use crate::wifi::{Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiError, WifiLinkState, WifiNicRole};
use std::{
    collections::{HashMap, HashSet},
    net::Ipv4Addr,
};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

fn op(path: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap()
}

fn manager_props(
    primary: &str,
    active: &[&str],
    devices: &[&str],
) -> HashMap<String, OwnedVariant> {
    let mut props = HashMap::new();
    props.insert("PrimaryConnection".into(), ov(Variant::from(op(primary))));
    props.insert(
        "ActiveConnections".into(),
        ov(Variant::from(
            active.iter().map(|p| op(p)).collect::<Vec<_>>(),
        )),
    );
    props.insert(
        "Devices".into(),
        ov(Variant::from(
            devices.iter().map(|p| op(p)).collect::<Vec<_>>(),
        )),
    );
    props.insert("WirelessEnabled".into(), OwnedVariant::from(true));
    props.insert("WirelessHardwareEnabled".into(), OwnedVariant::from(true));
    props
}

fn active_conn_props(
    id: &str,
    default4: bool,
    default6: bool,
    devices: &[&str],
    conn_path: &str,
) -> HashMap<String, OwnedVariant> {
    let mut props = HashMap::new();
    props.insert("Id".into(), ov(Variant::from(id.to_owned())));
    props.insert("Uuid".into(), ov(Variant::from(format!("uuid-{id}"))));
    props.insert("Default".into(), OwnedVariant::from(default4));
    props.insert("Default6".into(), OwnedVariant::from(default6));
    props.insert(
        "Devices".into(),
        ov(Variant::from(
            devices.iter().map(|p| op(p)).collect::<Vec<_>>(),
        )),
    );
    props.insert("Connection".into(), ov(Variant::from(op(conn_path))));
    props
}

#[tokio::test]
async fn manager_snapshot_fails_closed_when_primary_connection_props_cannot_be_read() {
    let primary = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let props = manager_props(
        primary,
        &[primary],
        &["/org/freedesktop/NetworkManager/Devices/2"],
    );

    let res = build_manager_snapshot_with(&props, Vec::new(), |path| {
        let path = path.to_owned();
        async move { Err(WifiError::Io(format!("failed reading {path}"))) }
    })
    .await;

    assert!(
        matches!(res, Err(WifiError::Io(_))),
        "snapshot must fail closed when PrimaryConnection properties cannot be read"
    );
}

#[tokio::test]
async fn manager_snapshot_fails_closed_when_non_primary_active_connection_props_fail() {
    let primary = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let secondary_default6 = "/org/freedesktop/NetworkManager/ActiveConnection/2";
    let props = manager_props(
        primary,
        &[primary, secondary_default6],
        &[
            "/org/freedesktop/NetworkManager/Devices/1",
            "/org/freedesktop/NetworkManager/Devices/2",
        ],
    );

    let res = build_manager_snapshot_with(&props, Vec::new(), |path| {
        let path = path.to_owned();
        async move {
            if path == primary {
                Ok(active_conn_props(
                    "Wired",
                    true,
                    false,
                    &["/org/freedesktop/NetworkManager/Devices/1"],
                    "/org/freedesktop/NetworkManager/Settings/1",
                ))
            } else {
                Err(WifiError::Timeout(format!("timeout reading {path}")))
            }
        }
    })
    .await;

    assert!(
        matches!(res, Err(WifiError::Timeout(_))),
        "snapshot must fail closed when any ActiveConnection properties cannot be verified"
    );
}

#[tokio::test]
async fn manager_snapshot_collects_primary_default_and_agent_connections_when_healthy() {
    let primary = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let v6_default = "/org/freedesktop/NetworkManager/ActiveConnection/2";
    let agent_wd = "/org/freedesktop/NetworkManager/ActiveConnection/3";
    let props = manager_props(
        primary,
        &[primary, v6_default, agent_wd],
        &[
            "/org/freedesktop/NetworkManager/Devices/1",
            "/org/freedesktop/NetworkManager/Devices/2",
            "/org/freedesktop/NetworkManager/Devices/3",
        ],
    );

    let snap = build_manager_snapshot_with(&props, Vec::new(), |path| {
        let path = path.to_owned();
        async move {
            if path == primary {
                Ok(active_conn_props(
                    "Wired",
                    true,
                    false,
                    &["/org/freedesktop/NetworkManager/Devices/1"],
                    "/org/freedesktop/NetworkManager/Settings/1",
                ))
            } else if path == v6_default {
                Ok(active_conn_props(
                    "OfficeWiFi",
                    false,
                    true,
                    &["/org/freedesktop/NetworkManager/Devices/2"],
                    "/org/freedesktop/NetworkManager/Settings/2",
                ))
            } else {
                Ok(active_conn_props(
                    "lp-agent-wd-wlan2-a1b2c3d4",
                    false,
                    false,
                    &["/org/freedesktop/NetworkManager/Devices/3"],
                    "/org/freedesktop/NetworkManager/Settings/3",
                ))
            }
        }
    })
    .await
    .expect("healthy manager snapshot");

    assert!(
        snap.protected_device_paths
            .contains("/org/freedesktop/NetworkManager/Devices/1")
    );
    assert!(
        snap.protected_device_paths
            .contains("/org/freedesktop/NetworkManager/Devices/2")
    );
    assert!(
        !snap
            .protected_device_paths
            .contains("/org/freedesktop/NetworkManager/Devices/3")
    );
    assert!(snap.active_details.iter().any(|ac| {
        ac.path.as_str() == agent_wd
            && ac
                .id
                .as_deref()
                .is_some_and(crate::wifi::linux::nm::is_agent_managed_connection_id)
    }));
    assert!(snap.is_active_connection_protected(primary));
    assert!(snap.is_active_connection_protected(v6_default));
    assert!(!snap.is_active_connection_protected(agent_wd));
    assert!(
        snap.protected_settings_paths
            .contains("/org/freedesktop/NetworkManager/Settings/1")
    );
    assert!(
        !snap
            .protected_settings_paths
            .contains("/org/freedesktop/NetworkManager/Settings/3")
    );

    let selected = select_leftover_active_connections(&snap, &HashSet::new());
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].path.as_str(), agent_wd);

    // Extra hint-protected device path prevents recovery from touching that connection too.
    let extra = HashSet::from(["/org/freedesktop/NetworkManager/Devices/3".to_owned()]);
    assert!(select_leftover_active_connections(&snap, &extra).is_empty());
}

#[tokio::test]
async fn manager_snapshot_fails_closed_on_missing_devices_and_missing_default_flags() {
    let primary = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let missing_devices_props = manager_props(
        primary,
        &[primary],
        &["/org/freedesktop/NetworkManager/Devices/1"],
    );
    let err = build_manager_snapshot_with(&missing_devices_props, Vec::new(), |_| async {
        let mut p = HashMap::new();
        p.insert("Id".into(), ov(Variant::from("Wired".to_owned())));
        p.insert("Default".into(), OwnedVariant::from(true));
        p.insert("Default6".into(), OwnedVariant::from(false));
        Ok(p)
    })
    .await;
    assert!(matches!(err, Err(WifiError::Io(_))));

    // Missing Default/Default6 flags on a non-primary active connection default to protected.
    let ac2 = "/org/freedesktop/NetworkManager/ActiveConnection/2";
    let props = manager_props("/", &[ac2], &["/org/freedesktop/NetworkManager/Devices/2"]);
    let snap = build_manager_snapshot_with(&props, Vec::new(), |_| async {
        let mut p = HashMap::new();
        p.insert(
            "Id".into(),
            ov(Variant::from("lp-agent-wd-wlan1-1".to_owned())),
        );
        p.insert(
            "Devices".into(),
            ov(Variant::from(vec![op(
                "/org/freedesktop/NetworkManager/Devices/2",
            )])),
        );
        Ok(p)
    })
    .await
    .expect("snapshot parses with conservative default flags");
    assert!(
        snap.protected_device_paths
            .contains("/org/freedesktop/NetworkManager/Devices/2")
    );
    assert!(snap.is_active_connection_protected(ac2));
    assert!(select_leftover_active_connections(&snap, &HashSet::new()).is_empty());
}

#[test]
fn linux_backend_remembers_latest_non_empty_uplink_hint() {
    let backend = LinuxWifiDirectBackend::new();
    assert!(backend.effective_uplink_hint(None).is_none());

    let hint1 = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    assert_eq!(
        backend.effective_uplink_hint(Some(&hint1)),
        Some(hint1.clone())
    );
    // Empty hint does not erase remembered hint.
    assert_eq!(
        backend.effective_uplink_hint(Some(&UplinkHint::default())),
        Some(hint1.clone())
    );
    assert_eq!(backend.effective_uplink_hint(None), Some(hint1));

    let hint2 = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(198, 51, 100, 20)),
        ..Default::default()
    };
    assert_eq!(
        backend.effective_uplink_hint(Some(&hint2)),
        Some(hint2.clone())
    );
    assert_eq!(backend.effective_uplink_hint(None), Some(hint2));
}

fn resolved_dev(
    path: &str,
    iface: &str,
    is_primary_uplink: bool,
    active_connection: Option<&str>,
) -> ResolvedWifiDevice {
    ResolvedWifiDevice {
        path: op(path),
        interface: iface.to_owned(),
        ip_interface: iface.to_owned(),
        if_index: Some(4),
        managed: true,
        nm_state: 30,
        active_connection: active_connection.map(op),
        ip4_config: None,
        ip6_config: None,
        dhcp4_config: None,
        ipv4_addrs: Vec::new(),
        is_primary_uplink,
        global_wifi_enabled: true,
    }
}

#[tokio::test]
async fn linux_empty_hint_and_no_default_route_fails_closed_for_active_ops_and_unverified_disconnect()
 {
    let agent_ac = "/org/freedesktop/NetworkManager/ActiveConnection/9";
    let agent_settings = "/org/freedesktop/NetworkManager/Settings/9";
    let user_ac = "/org/freedesktop/NetworkManager/ActiveConnection/10";
    let user_settings = "/org/freedesktop/NetworkManager/Settings/10";
    let dev1 = "/org/freedesktop/NetworkManager/Devices/1";
    let dev2 = "/org/freedesktop/NetworkManager/Devices/2";

    let props = manager_props("/", &[agent_ac, user_ac], &[dev1, dev2]);
    let snap = build_manager_snapshot_with(&props, Vec::new(), |path| async move {
        if path == agent_ac {
            Ok(active_conn_props(
                "lp-agent-wd-wlan1-deadbeef",
                false,
                false,
                &[dev2],
                agent_settings,
            ))
        } else {
            Ok(active_conn_props(
                "OfficeUserLan",
                false,
                false,
                &[dev1],
                user_settings,
            ))
        }
    })
    .await
    .unwrap();

    assert!(!snap.has_primary_uplink_evidence(None));

    // Enumeration fails closed: physical Wi-Fi NIC is marked UplinkProtected.
    let (is_uplink, role) = classify_linux_wifi_device(
        &snap,
        dev2,
        "wlan1",
        Some(4),
        &[],
        true,
        true,
        WifiLinkState::Disconnected,
        false,
        None,
    );
    assert!(is_uplink);
    assert_eq!(role, WifiNicRole::UplinkProtected);

    // Scan and connect MUST both refuse when primary-uplink evidence is absent.
    let dev_wlan1 = resolved_dev(dev2, "wlan1", false, None);
    assert!(matches!(
        guard_linux_scan(&snap, &dev_wlan1, PrimaryUplinkKind::Wired, None),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_linux_connect(&snap, &dev_wlan1, PrimaryUplinkKind::Wired, None),
        Err(WifiError::PermissionDenied(_))
    ));

    // Disconnect refuses unverified tracked connection (not confirmed as non-default agent conn).
    let unverified = TrackedNmConnection {
        active_connection_path: op("/org/freedesktop/NetworkManager/ActiveConnection/99"),
        settings_path: op("/org/freedesktop/NetworkManager/Settings/99"),
        connection_id: "lp-agent-wd-wlan1-99".into(),
        connection_uuid: "uuid-lp-agent-wd-wlan1-99".into(),
        device_path: op(dev2),
        ssid: "DIRECT-TEST".into(),
    };
    assert!(matches!(
        plan_linux_disconnect(&snap, "wlan1", Some(&dev_wlan1), Some(&unverified), None),
        Err(WifiError::PermissionDenied(_))
    ));

    // Without primary-uplink evidence, disconnect AND startup recovery MUST fail closed even for
    // a verified non-default `lp-agent-wd-*` connection (Blocking #4 tightening).
    let dev_user = resolved_dev(dev1, "wlan0", false, Some(user_ac));
    assert!(matches!(
        plan_linux_disconnect(&snap, "wlan0", Some(&dev_user), None, None),
        Err(WifiError::PermissionDenied(_))
    ));

    let verified = TrackedNmConnection {
        active_connection_path: op(agent_ac),
        settings_path: op(agent_settings),
        connection_id: "lp-agent-wd-wlan1-deadbeef".into(),
        connection_uuid: "uuid-lp-agent-wd-wlan1-deadbeef".into(),
        device_path: op(dev2),
        ssid: "DIRECT-TEST".into(),
    };
    let dev_agent = resolved_dev(dev2, "wlan1", false, Some(agent_ac));
    assert!(matches!(
        plan_linux_disconnect(&snap, "wlan1", Some(&dev_agent), Some(&verified), None),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        plan_linux_disconnect(&snap, "wlan1", Some(&dev_agent), None, None),
        Err(WifiError::PermissionDenied(_))
    ));
    assert_eq!(
        guard_linux_recover(&snap, PrimaryUplinkKind::Wired, None),
        Err(WifiError::UplinkUnknown)
    );

    // Once concrete primary-uplink evidence exists, user connections produce an empty deactivate
    // plan while verified non-default `lp-agent-wd-*` connections can be cleanly deactivated.
    let hint_primary = UplinkHint {
        protected_nic_ids: vec!["eth0".into()],
        ..Default::default()
    };
    let user_plan =
        plan_linux_disconnect(&snap, "wlan0", Some(&dev_user), None, Some(&hint_primary)).unwrap();
    assert!(user_plan.deactivate.is_empty());
    let agent_plan = plan_linux_disconnect(
        &snap,
        "wlan1",
        Some(&dev_agent),
        Some(&verified),
        Some(&hint_primary),
    )
    .unwrap();
    assert!(agent_plan.remove_tracked);
    assert_eq!(
        agent_plan.deactivate,
        vec![(op(agent_ac), Some(op(agent_settings)))]
    );
    assert_eq!(
        guard_linux_recover(&snap, PrimaryUplinkKind::Wired, Some(&hint_primary)),
        Ok(())
    );
    assert_eq!(
        guard_linux_recover(&snap, PrimaryUplinkKind::Wireless, Some(&hint_primary)),
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert_eq!(
        guard_linux_recover(&snap, PrimaryUplinkKind::Unknown, Some(&hint_primary)),
        Err(WifiError::UplinkUnknown)
    );

    // Recovery only touches the non-default `lp-agent-wd-*` connection, never `OfficeUserLan`.
    let leftover = select_leftover_active_connections(&snap, &HashSet::new());
    assert_eq!(leftover.len(), 1);
    assert_eq!(leftover[0].path.as_str(), agent_ac);
}

#[tokio::test]
async fn linux_ipv6_only_default6_and_same_subnet_hint_match_windows_fail_closed_policy() {
    let v6_ac = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let v6_settings = "/org/freedesktop/NetworkManager/Settings/1";
    let dev0 = "/org/freedesktop/NetworkManager/Devices/1";
    let dev1 = "/org/freedesktop/NetworkManager/Devices/2";

    // 1. Pure IPv6 internet (`Default=false`, `Default6=true`, empty hint, PrimaryConnection="/"):
    //    `wlan0` is protected; `wlan1` is eligible for scan/connect.
    let props_v6 = manager_props("/", &[v6_ac], &[dev0, dev1]);
    let snap_v6 = build_manager_snapshot_with(&props_v6, Vec::new(), |_| async {
        Ok(active_conn_props(
            "OfficeIPv6",
            false,
            true,
            &[dev0],
            v6_settings,
        ))
    })
    .await
    .unwrap();
    assert!(snap_v6.has_primary_uplink_evidence(None));

    let (p0, r0) = classify_linux_wifi_device(
        &snap_v6,
        dev0,
        "wlan0",
        Some(2),
        &[],
        true,
        true,
        WifiLinkState::Connected,
        false,
        None,
    );
    assert!(p0);
    assert_eq!(r0, WifiNicRole::UplinkProtected);

    let (p1, r1) = classify_linux_wifi_device(
        &snap_v6,
        dev1,
        "wlan1",
        Some(4),
        &[],
        true,
        true,
        WifiLinkState::Disconnected,
        false,
        None,
    );
    assert!(!p1);
    assert_eq!(r1, WifiNicRole::Eligible);

    let dev_primary = resolved_dev(dev0, "wlan0", true, Some(v6_ac));
    let dev_secondary = resolved_dev(dev1, "wlan1", false, None);
    assert!(matches!(
        guard_linux_scan(&snap_v6, &dev_primary, PrimaryUplinkKind::Wired, None),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_linux_connect(&snap_v6, &dev_primary, PrimaryUplinkKind::Wired, None),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(guard_linux_scan(&snap_v6, &dev_secondary, PrimaryUplinkKind::Wired, None).is_ok());
    assert!(guard_linux_connect(&snap_v6, &dev_secondary, PrimaryUplinkKind::Wired, None).is_ok());
    assert_eq!(
        guard_linux_scan(&snap_v6, &dev_secondary, PrimaryUplinkKind::Wireless, None),
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert_eq!(
        guard_linux_connect(&snap_v6, &dev_secondary, PrimaryUplinkKind::Unknown, None),
        Err(WifiError::UplinkUnknown)
    );

    // 2. Same-subnet LAN without any default route:
    //    - Concrete non-loopback `UplinkHint` protects `wlan0` and unlocks `wlan1`.
    //    - Loopback-only `UplinkHint` fails closed on both scan and connect.
    let props_lan = manager_props("/", &[], &[dev0, dev1]);
    let snap_lan = build_manager_snapshot_with(&props_lan, Vec::new(), |_| async {
        unreachable!("no active connections")
    })
    .await
    .unwrap();

    let lan_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    assert!(snap_lan.has_primary_uplink_evidence(Some(&lan_hint)));
    let (lan_p0, lan_r0) = classify_linux_wifi_device(
        &snap_lan,
        dev0,
        "wlan0",
        Some(2),
        &[Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
        true,
        true,
        WifiLinkState::Connected,
        false,
        Some(&lan_hint),
    );
    assert!(lan_p0);
    assert_eq!(lan_r0, WifiNicRole::UplinkProtected);
    assert!(
        guard_linux_connect(
            &snap_lan,
            &dev_secondary,
            PrimaryUplinkKind::Wired,
            Some(&lan_hint)
        )
        .is_ok()
    );

    let loopback_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::LOCALHOST),
        platform_peer_ip: Some(Ipv4Addr::LOCALHOST),
        ..Default::default()
    };
    assert!(!snap_lan.has_primary_uplink_evidence(Some(&loopback_hint)));
    assert!(matches!(
        guard_linux_scan(
            &snap_lan,
            &dev_secondary,
            PrimaryUplinkKind::Wired,
            Some(&loopback_hint)
        ),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_linux_connect(
            &snap_lan,
            &dev_secondary,
            PrimaryUplinkKind::Wired,
            Some(&loopback_hint)
        ),
        Err(WifiError::PermissionDenied(_))
    ));

    // 3. Even an `lp-agent-wd-*` connection carrying Default=true or Default6=true is treated as
    //    protected and MUST be refused by both disconnect and recovery.
    let agent_def_ac = "/org/freedesktop/NetworkManager/ActiveConnection/5";
    let agent_def_settings = "/org/freedesktop/NetworkManager/Settings/5";
    let props_def = manager_props("/", &[agent_def_ac], &[dev1]);
    let snap_def = build_manager_snapshot_with(&props_def, Vec::new(), |_| async {
        Ok(active_conn_props(
            "lp-agent-wd-wlan1-abc123",
            false,
            true,
            &[dev1],
            agent_def_settings,
        ))
    })
    .await
    .unwrap();
    let tracked_def = TrackedNmConnection {
        active_connection_path: op(agent_def_ac),
        settings_path: op(agent_def_settings),
        connection_id: "lp-agent-wd-wlan1-abc123".into(),
        connection_uuid: "uuid-lp-agent-wd-wlan1-abc123".into(),
        device_path: op(dev1),
        ssid: "DIRECT-TEST".into(),
    };
    assert!(matches!(
        plan_linux_disconnect(
            &snap_def,
            "wlan1",
            Some(&resolved_dev(dev1, "wlan1", false, Some(agent_def_ac))),
            Some(&tracked_def),
            None,
        ),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(select_leftover_active_connections(&snap_def, &HashSet::new()).is_empty());
}

#[tokio::test]
async fn linux_primary_uplink_classifier_handles_wired_wireless_unknown_and_failover() {
    let ac_eth = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let ac_wifi = "/org/freedesktop/NetworkManager/ActiveConnection/2";
    let dev_eth = "/org/freedesktop/NetworkManager/Devices/1";
    let dev_wlan0 = "/org/freedesktop/NetworkManager/Devices/2";
    let dev_wlan1 = "/org/freedesktop/NetworkManager/Devices/3";
    let dev_tun = "/org/freedesktop/NetworkManager/Devices/4";

    let eth_up = LinuxDeviceSummary {
        path: dev_eth.into(),
        device_type: NM_DEVICE_TYPE_ETHERNET,
        interface: "eth0".into(),
        if_index: Some(2),
        nm_state: NM_DEVICE_STATE_ACTIVATED,
        real: true,
        ipv4_addrs: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
        sysfs_evidence: Some(LinuxSysfsNicEvidence::proven_wired_for_tests("eth0")),
    };
    let wlan0_up = LinuxDeviceSummary {
        path: dev_wlan0.into(),
        device_type: NM_DEVICE_TYPE_WIFI,
        interface: "wlan0".into(),
        if_index: Some(3),
        nm_state: NM_DEVICE_STATE_ACTIVATED,
        real: true,
        ipv4_addrs: vec![Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 10), 24)],
        sysfs_evidence: None,
    };
    let wlan1_idle = LinuxDeviceSummary {
        path: dev_wlan1.into(),
        device_type: NM_DEVICE_TYPE_WIFI,
        interface: "wlan1".into(),
        if_index: Some(4),
        nm_state: NM_DEVICE_STATE_DISCONNECTED,
        real: true,
        ipv4_addrs: Vec::new(),
        sysfs_evidence: None,
    };

    // 1. Wired primary + secondary Wi-Fi -> Wired.
    let props_wired = manager_props(ac_eth, &[ac_eth], &[dev_eth, dev_wlan1]);
    let snap_wired = build_manager_snapshot_with(&props_wired, Vec::new(), |_| async {
        Ok(active_conn_props(
            "Wired",
            true,
            false,
            &[dev_eth],
            "/org/freedesktop/NetworkManager/Settings/1",
        ))
    })
    .await
    .unwrap();
    let wired_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        ..Default::default()
    };
    assert_eq!(
        classify_linux_primary_uplink(
            &snap_wired,
            &[eth_up.clone(), wlan1_idle.clone()],
            Some(&wired_hint)
        ),
        PrimaryUplinkKind::Wired
    );

    // 2. Wireless primary + idle secondary Wi-Fi -> Wireless.
    let props_wifi = manager_props(ac_wifi, &[ac_wifi], &[dev_wlan0, dev_wlan1]);
    let snap_wifi = build_manager_snapshot_with(&props_wifi, Vec::new(), |_| async {
        Ok(active_conn_props(
            "OfficeWiFi",
            true,
            false,
            &[dev_wlan0],
            "/org/freedesktop/NetworkManager/Settings/2",
        ))
    })
    .await
    .unwrap();
    let local_hint = UplinkHint::local_platform();
    assert_eq!(
        classify_linux_primary_uplink(
            &snap_wifi,
            &[wlan0_up.clone(), wlan1_idle.clone()],
            Some(&local_hint)
        ),
        PrimaryUplinkKind::Wireless
    );

    // 3. Cable unplugged failover: `eth0` drops to DISCONNECTED while `PrimaryConnection` moved
    //    to `wlan0`; stale wired `UplinkHint` must NOT keep it Wired.
    let mut eth_down = eth_up.clone();
    eth_down.nm_state = NM_DEVICE_STATE_DISCONNECTED;
    assert_eq!(
        classify_linux_primary_uplink(
            &snap_wifi,
            &[eth_down, wlan0_up.clone(), wlan1_idle.clone()],
            Some(&wired_hint)
        ),
        PrimaryUplinkKind::Wireless
    );

    // 4. Cellular modem -> Wireless.
    let modem = LinuxDeviceSummary {
        path: dev_eth.into(),
        device_type: NM_DEVICE_TYPE_MODEM,
        interface: "wwan0".into(),
        if_index: Some(8),
        nm_state: NM_DEVICE_STATE_ACTIVATED,
        real: true,
        ipv4_addrs: Vec::new(),
        sysfs_evidence: None,
    };
    assert_eq!(
        classify_linux_primary_uplink(&snap_wired, &[modem], Some(&local_hint)),
        PrimaryUplinkKind::Wireless
    );

    // 5. Unknown/tunnel primary device or Ethernet without sysfs proof -> Unknown (fail closed).
    let mut virtual_eth_no_sysfs = eth_up.clone();
    virtual_eth_no_sysfs.sysfs_evidence = None;
    assert_eq!(
        classify_linux_primary_uplink(&snap_wired, &[virtual_eth_no_sysfs], None),
        PrimaryUplinkKind::Unknown
    );
    let tun = LinuxDeviceSummary {
        path: dev_tun.into(),
        device_type: 16, // NM_DEVICE_TYPE_TUN
        interface: "tun0".into(),
        if_index: Some(9),
        nm_state: NM_DEVICE_STATE_ACTIVATED,
        real: false,
        ipv4_addrs: vec![Ipv4Cidr::new(Ipv4Addr::new(192, 0, 2, 5), 24)],
        sysfs_evidence: None,
    };
    let props_tun = manager_props(ac_eth, &[ac_eth], &[dev_tun]);
    let snap_tun = build_manager_snapshot_with(&props_tun, Vec::new(), |_| async {
        Ok(active_conn_props(
            "VPN",
            true,
            false,
            &[dev_tun],
            "/org/freedesktop/NetworkManager/Settings/4",
        ))
    })
    .await
    .unwrap();
    assert_eq!(
        classify_linux_primary_uplink(&snap_tun, &[tun], None),
        PrimaryUplinkKind::Unknown
    );
    assert_eq!(
        classify_linux_primary_uplink(&snap_wired, &[wlan1_idle], None),
        PrimaryUplinkKind::Unknown
    );
}
