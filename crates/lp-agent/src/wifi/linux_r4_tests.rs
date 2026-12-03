//! Round-4 regression tests for Blocking #5:
//! - Exact activation-instance ownership (`path`, `Id`, `Uuid`, `Connection`, `Devices`); never
//!   deactivates an unrelated `lp-agent-wd-*` connection.
//! - Positive post-activation isolation proof across `Default`, `Default6`, `IP4Config` DNS &
//!   routes, `IP6Config` DNS & routes, and live kernel Netlink default routes.
//! - Safe reclamation of this agent's OWN exact activation when it unexpectedly carries a default
//!   route on a non-primary secondary NIC while wired primary uplink is proven elsewhere.
//! - End-to-end execution of the REAL `LinuxWifiDirectBackend` over `SimNmDbus`.

#[path = "linux_r4_sim_dbus.rs"]
mod sim_dbus;

use self::sim_dbus::{SimConnectFault, SimNmDbus};
use super::{
    LinuxWifiDirectBackend, TrackedNmConnection,
    dbus::ResolvedWifiDevice,
    guard::plan_linux_disconnect,
    isolation::{
        extract_linux_isolation_evidence, parse_ip4_nameservers_strict, parse_ip4_routes_strict,
        parse_ip6_isolation_strict, verify_linux_isolation_evidence,
    },
    net::LinuxDefaultRoute,
    scan::{ActiveConnectionSnapshot, ManagerSnapshot},
    test_owned_variant as ov,
};
use crate::wifi::{
    Ipv4Cidr, UplinkHint, WifiDisconnectOutcome, WifiError,
    pool::{WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
    secrets::WifiSecretStore,
    uplink::WifiDirectConfig,
};
use lp_agent_proto::WifiSecurityKind;
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

fn op(s: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(s).unwrap()
}

fn resolved_dev(
    path: &str,
    interface: &str,
    is_primary_uplink: bool,
    active_connection: Option<&str>,
) -> ResolvedWifiDevice {
    ResolvedWifiDevice {
        path: op(path),
        interface: interface.to_owned(),
        ip_interface: interface.to_owned(),
        if_index: Some(12),
        managed: true,
        nm_state: 100,
        active_connection: active_connection.map(op),
        ip4_config: None,
        ip6_config: None,
        dhcp4_config: None,
        ipv4_addrs: Vec::new(),
        is_primary_uplink,
        global_wifi_enabled: true,
    }
}

#[test]
fn r4_b5_unrelated_prefixed_connection_must_not_be_deactivated() {
    let dev_eth = "/org/freedesktop/NetworkManager/Devices/1";
    let dev_wlan1 = "/org/freedesktop/NetworkManager/Devices/2";
    let eth_ac = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let eth_settings = "/org/freedesktop/NetworkManager/Settings/1";
    let foreign_ac = "/org/freedesktop/NetworkManager/ActiveConnection/77";
    let foreign_settings = "/org/freedesktop/NetworkManager/Settings/77";

    let snap = ManagerSnapshot {
        devices: vec![op(dev_eth), op(dev_wlan1)],
        primary_connection: Some(op(eth_ac)),
        active_details: vec![
            ActiveConnectionSnapshot {
                path: op(eth_ac),
                id: Some("Wired".into()),
                uuid: Some("uuid-wired".into()),
                connection_path: Some(op(eth_settings)),
                devices: vec![op(dev_eth)],
                is_primary: true,
                default4: true,
                default6: false,
            },
            ActiveConnectionSnapshot {
                path: op(foreign_ac),
                id: Some("lp-agent-wd-wlan1-other".into()),
                uuid: Some("uuid-foreign-77".into()),
                connection_path: Some(op(foreign_settings)),
                devices: vec![op(dev_wlan1)],
                is_primary: false,
                default4: false,
                default6: false,
            },
        ],
        global_wifi_enabled: true,
        protected_device_paths: HashSet::from([dev_eth.to_owned()]),
        protected_settings_paths: HashSet::from([eth_settings.to_owned()]),
    };

    let dev = resolved_dev(dev_wlan1, "wlan1", false, Some(foreign_ac));
    let hint = UplinkHint {
        protected_nic_ids: vec!["eth0".into()],
        ..Default::default()
    };

    let plan_no_tracked =
        plan_linux_disconnect(&snap, "wlan1", Some(&dev), None, Some(&hint)).unwrap();
    assert!(plan_no_tracked.deactivate.is_empty());
    assert_eq!(
        plan_no_tracked.outcome,
        WifiDisconnectOutcome::SupersededByOtherConnection
    );

    let old_tracked = TrackedNmConnection {
        active_connection_path: op("/org/freedesktop/NetworkManager/ActiveConnection/10"),
        settings_path: op("/org/freedesktop/NetworkManager/Settings/10"),
        connection_id: "lp-agent-wd-wlan1-old10".into(),
        connection_uuid: "uuid-old-10".into(),
        device_path: op(dev_wlan1),
        ssid: "DIRECT-OLD".into(),
    };
    let plan_diff_tracked =
        plan_linux_disconnect(&snap, "wlan1", Some(&dev), Some(&old_tracked), Some(&hint)).unwrap();
    assert!(plan_diff_tracked.deactivate.is_empty());
    assert_eq!(
        plan_diff_tracked.outcome,
        WifiDisconnectOutcome::SupersededByOtherConnection
    );

    let wrong_uuid_tracked = TrackedNmConnection {
        active_connection_path: op(foreign_ac),
        settings_path: op(foreign_settings),
        connection_id: "lp-agent-wd-wlan1-other".into(),
        connection_uuid: "uuid-different".into(),
        device_path: op(dev_wlan1),
        ssid: "DIRECT-OTHER".into(),
    };
    let plan_wrong_uuid = plan_linux_disconnect(
        &snap,
        "wlan1",
        Some(&dev),
        Some(&wrong_uuid_tracked),
        Some(&hint),
    )
    .unwrap();
    assert!(plan_wrong_uuid.deactivate.is_empty());
    assert_eq!(
        plan_wrong_uuid.outcome,
        WifiDisconnectOutcome::SupersededByOtherConnection
    );
}

#[test]
fn r4_b5_own_leaked_default_route_activation_is_reclaimed_only_with_other_primary() {
    let dev_eth = "/org/freedesktop/NetworkManager/Devices/1";
    let dev_wlan1 = "/org/freedesktop/NetworkManager/Devices/2";
    let eth_ac = "/org/freedesktop/NetworkManager/ActiveConnection/1";
    let eth_settings = "/org/freedesktop/NetworkManager/Settings/1";
    let own_ac = "/org/freedesktop/NetworkManager/ActiveConnection/20";
    let own_settings = "/org/freedesktop/NetworkManager/Settings/20";

    let snap = ManagerSnapshot {
        devices: vec![op(dev_eth), op(dev_wlan1)],
        primary_connection: Some(op(eth_ac)),
        active_details: vec![
            ActiveConnectionSnapshot {
                path: op(eth_ac),
                id: Some("Wired".into()),
                uuid: Some("uuid-wired".into()),
                connection_path: Some(op(eth_settings)),
                devices: vec![op(dev_eth)],
                is_primary: true,
                default4: true,
                default6: false,
            },
            ActiveConnectionSnapshot {
                path: op(own_ac),
                id: Some("lp-agent-wd-wlan1-own20".into()),
                uuid: Some("uuid-own-20".into()),
                connection_path: Some(op(own_settings)),
                devices: vec![op(dev_wlan1)],
                is_primary: false,
                default4: true,
                default6: false,
            },
        ],
        global_wifi_enabled: true,
        protected_device_paths: HashSet::from([dev_eth.to_owned(), dev_wlan1.to_owned()]),
        protected_settings_paths: HashSet::from([eth_settings.to_owned(), own_settings.to_owned()]),
    };

    let dev = resolved_dev(dev_wlan1, "wlan1", true, Some(own_ac));
    let tracked = TrackedNmConnection {
        active_connection_path: op(own_ac),
        settings_path: op(own_settings),
        connection_id: "lp-agent-wd-wlan1-own20".into(),
        connection_uuid: "uuid-own-20".into(),
        device_path: op(dev_wlan1),
        ssid: "DIRECT-LEAK".into(),
    };
    let hint = UplinkHint {
        protected_nic_ids: vec!["eth0".into()],
        ..Default::default()
    };

    let plan = plan_linux_disconnect(&snap, "wlan1", Some(&dev), Some(&tracked), Some(&hint))
        .expect("own leaked default-route activation MUST be reclaimed when wired primary exists");
    assert_eq!(plan.deactivate, vec![(op(own_ac), Some(op(own_settings)))]);
    assert!(plan.remove_tracked);
    assert_eq!(plan.outcome, WifiDisconnectOutcome::Cleaned);

    let bad_hint = UplinkHint {
        protected_nic_ids: vec!["wlan1".into()],
        ..Default::default()
    };
    assert!(matches!(
        plan_linux_disconnect(&snap, "wlan1", Some(&dev), Some(&tracked), Some(&bad_hint)),
        Err(WifiError::PermissionDenied(_))
    ));
}

#[test]
fn r4_b5_positive_isolation_proof_rejects_missing_malformed_and_leaked_fields() {
    let empty_map: HashMap<String, OwnedVariant> = HashMap::new();
    assert!(parse_ip4_nameservers_strict(&empty_map).is_err());
    assert!(parse_ip4_routes_strict(&empty_map).is_err());
    assert!(parse_ip6_isolation_strict(&empty_map).is_err());

    let mut bad_type = HashMap::new();
    bad_type.insert("NameserverData".into(), ov(Variant::from("not-an-array")));
    bad_type.insert("RouteData".into(), ov(Variant::from(42u32)));
    assert!(parse_ip4_nameservers_strict(&bad_type).is_err());
    assert!(parse_ip4_routes_strict(&bad_type).is_err());

    let mut ac_clean = HashMap::new();
    ac_clean.insert("Default".into(), OwnedVariant::from(false));
    ac_clean.insert("Default6".into(), OwnedVariant::from(false));
    let mut ip4_clean = HashMap::new();
    ip4_clean.insert(
        "NameserverData".into(),
        ov(Variant::from(Vec::<HashMap<String, OwnedVariant>>::new())),
    );
    ip4_clean.insert(
        "RouteData".into(),
        ov(Variant::from(Vec::<HashMap<String, OwnedVariant>>::new())),
    );
    let ev = extract_linux_isolation_evidence(&ac_clean, &ip4_clean, None).unwrap();
    assert!(verify_linux_isolation_evidence(&ev, Some(12), Some(&[])).is_ok());

    let mut ac_missing_d6 = HashMap::new();
    ac_missing_d6.insert("Default".into(), OwnedVariant::from(false));
    assert!(extract_linux_isolation_evidence(&ac_missing_d6, &ip4_clean, None).is_err());

    let mut r_def: HashMap<String, OwnedVariant> = HashMap::new();
    r_def.insert("dest".into(), ov(Variant::from("0.0.0.0".to_owned())));
    r_def.insert("prefix".into(), OwnedVariant::from(0u32));
    let mut ip4_def_route = ip4_clean.clone();
    ip4_def_route.insert("RouteData".into(), ov(Variant::from(vec![r_def])));
    let ev_def = extract_linux_isolation_evidence(&ac_clean, &ip4_def_route, None).unwrap();
    assert!(verify_linux_isolation_evidence(&ev_def, Some(12), Some(&[])).is_err());

    let kernel_leak = vec![LinuxDefaultRoute {
        family_v6: false,
        if_index: 12,
        if_name: Some("wlan1".into()),
        metric: 20_000,
        table: 254,
    }];
    assert!(verify_linux_isolation_evidence(&ev, Some(12), Some(&kernel_leak)).is_err());

    let mut ip6_dns = HashMap::new();
    ip6_dns.insert(
        "Nameservers".into(),
        ov(Variant::from(vec![vec![
            0x20u8, 0x01, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88,
        ]])),
    );
    ip6_dns.insert(
        "RouteData".into(),
        ov(Variant::from(Vec::<HashMap<String, OwnedVariant>>::new())),
    );
    let ev_v6 = extract_linux_isolation_evidence(&ac_clean, &ip4_clean, Some(&ip6_dns)).unwrap();
    assert!(verify_linux_isolation_evidence(&ev_v6, Some(12), Some(&[])).is_err());
}

#[tokio::test]
async fn r4_b5_real_linux_backend_end_to_end_over_simulated_nm_dbus() {
    let sim = SimNmDbus::wired_with_secondary();
    let backend = Arc::new(LinuxWifiDirectBackend::with_client(sim.clone()));
    let hint = UplinkHint {
        platform_local_addr: Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10)),
            50000,
        )),
        platform_peer_addrs: vec![SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1)),
            18088,
        )],
        protected_nic_ids: vec!["eth0".into()],
        protected_if_indices: vec![2],
        uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
        uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
        ..UplinkHint::default()
    };
    let pool = WifiConnectionPool::new(
        backend,
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(2),
            scan_timeout: Duration::from_secs(2),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
        hint,
    );

    let make_req = || WifiAcquireRequest {
        device_key: "020000020001",
        ssid: "Brother VC-500W 9501",
        bssid: Some("02:00:00:02:00:01"),
        security: WifiSecurityKind::Open,
        catalog_rule: None,
        explicit_passphrase: None,
        purpose: WifiAcquirePurpose::InteractiveOp,
        connect_timeout: Some(Duration::from_secs(2)),
    };

    // 1. Missing DNS properties -> MUST fail connect and reclaim!
    sim.set_fault(SimConnectFault::MissingDnsProps);
    let err1 = pool.acquire(make_req()).await.err().expect("must fail");
    assert!(err1.to_string().contains("DNS"), "err1={err1}");
    assert!(sim.state.lock().unwrap().wlan1_ac.is_none());

    // 2. Leaked 0.0.0.0/0 in RouteData -> MUST fail connect and reclaim!
    sim.set_fault(SimConnectFault::LeakedIp4DefaultRoute);
    let err2 = pool.acquire(make_req()).await.err().expect("must fail");
    assert!(err2.to_string().contains("路由"), "err2={err2}");
    assert!(sim.state.lock().unwrap().wlan1_ac.is_none());

    // 3. Own activation unexpectedly carrying Default=true -> MUST fail connect AND reclaim!
    sim.set_fault(SimConnectFault::LeakedDefault4);
    let err3 = pool.acquire(make_req()).await.err().expect("must fail");
    assert!(err3.to_string().contains("默认路由"), "err3={err3}");
    assert!(
        sim.state.lock().unwrap().wlan1_ac.is_none(),
        "leaked own Default=true activation MUST be reclaimed, not stuck forever!"
    );

    // 4. Clean activation -> succeeds, then disconnect_all cleans up cleanly.
    sim.set_fault(SimConnectFault::None);
    let lease = pool
        .acquire(make_req())
        .await
        .expect("clean isolated activation must succeed");
    assert_eq!(lease.lease().local_ip, Ipv4Addr::new(198, 51, 100, 20));
    lease.finish().await;
    let status = pool.disconnect_all_and_restore_status().await;
    assert!(status.is_cleaned(), "status={status:?}");
    assert!(sim.state.lock().unwrap().wlan1_ac.is_none());

    // 5. Persistent disk-backed profile named `lp-agent-wd-user-saved` -> recovery MUST NOT
    //    deactivate or delete it!
    let (user_ac, user_sp) = sim.inject_persistent_prefixed_profile_on_wlan1();
    let rec_status = pool.try_recover_leftover_state_status().await;
    assert!(rec_status.is_cleaned(), "rec_status={rec_status:?}");
    assert!(!sim.deactivated().contains(&user_ac));
    assert!(!sim.deleted_settings().contains(&user_sp));
    assert!(
        sim.state
            .lock()
            .unwrap()
            .active_conns
            .contains_key(&user_ac)
    );
}
