use super::*;
use crate::wifi::windows_profile::{
    WLAN_STATE_CONNECTED, WLAN_STATE_DISCONNECTED, WLAN_STATE_NOT_READY,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn sample_entry(nic_id: &str, if_index: u32) -> WindowsNicRestoreEntry {
    WindowsNicRestoreEntry {
        nic_id: nic_id.to_owned(),
        if_index: Some(if_index),
        ip_interface: WindowsIpInterfaceSnapshot {
            use_automatic_metric: true,
            metric: 35,
            disable_default_routes: false,
        },
        dns: Some(WindowsDnsSnapshot {
            domain: None,
            name_server: Some(String::new()),
            search_list: None,
            registration_enabled: 1,
            register_adapter_name: 0,
            enable_llmnr: 1,
            query_adapter_name: 1,
            profile_name_server: None,
        }),
        profile_name: Some("lp-agent-wd-test-DIRECT-TEST".into()),
        ssid: Some("DIRECT-TEST".into()),
        bssid: None,
        restore_state: Default::default(),
        captured_at: 1_700_000_000,
    }
}

#[test]
fn restore_store_roundtrips_preserves_original_baseline_and_removes_file_when_empty() {
    let dir = std::env::temp_dir().join(format!("lp-win-restore-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    assert!(!store.exists());

    let guid = "{11111111-2222-3333-4444-555555555555}";
    let original = sample_entry(guid, 12);
    assert!(store.record_if_absent(original.clone()).unwrap());
    assert!(store.exists());

    // Second record with mutated values must NOT overwrite original baseline.
    let mut mutated = original.clone();
    mutated.ip_interface.metric = 9999;
    mutated.ip_interface.disable_default_routes = true;
    assert!(!store.record_if_absent(mutated).unwrap());

    let loaded = store
        .get("wifi:11111111-2222-3333-4444-555555555555")
        .unwrap()
        .unwrap();
    assert_eq!(loaded, original);

    // Removing the last entry deletes the JSON file cleanly.
    let removed = store.remove(guid).unwrap();
    assert_eq!(removed, Some(original));
    assert!(!store.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn restore_plan_skips_primary_uplink_and_orders_disconnect_before_restore() {
    let primary = sample_entry("{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}", 5);
    let secondary = sample_entry("{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}", 12);
    let protected_ids = HashSet::new();
    let protected_ifs = HashSet::from([5u32]);

    let plan = build_restore_plan(
        &[primary, secondary.clone()],
        &protected_ids,
        &protected_ifs,
        true,
    );
    assert_eq!(
        plan,
        vec![
            RestoreAction::SkipProtected {
                nic_id: "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}".into(),
            },
            RestoreAction::DisconnectWlan {
                nic_id: secondary.nic_id.clone(),
            },
            RestoreAction::RestoreIpInterface {
                nic_id: secondary.nic_id.clone(),
                if_index: Some(12),
                settings: secondary.ip_interface,
            },
            RestoreAction::RestoreDns {
                nic_id: secondary.nic_id.clone(),
                settings: secondary.dns.unwrap(),
            },
            RestoreAction::RemoveSnapshotEntry {
                nic_id: secondary.nic_id,
            },
        ]
    );
}

#[test]
fn compute_protected_if_indices_protects_wifi_primary_uplink_and_best_route() {
    let adapters = vec![
        AdapterIpSnapshot {
            nic_id: "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}".into(),
            friendly_name: "Wi-Fi".into(),
            description: "Primary Wireless Adapter".into(),
            if_index: 7,
            ipv6_if_index: 7,
            if_type: IF_TYPE_IEEE80211_CONST,
            oper_up: true,
            mac_address: Some("02:00:00:00:00:07".into()),
            ipv4_addrs: vec![Ipv4CidrSerde {
                addr: Ipv4Addr::new(203, 0, 113, 10),
                prefix_len: 24,
            }],
            dhcp_server_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
            gateway_ips: vec![Ipv4Addr::new(203, 0, 113, 1)],
            dns_servers_v4: vec![Ipv4Addr::new(203, 0, 113, 53)],
            ipv4_metric: 25,
            ipv6_metric: 25,
            ..AdapterIpSnapshot::default()
        },
        AdapterIpSnapshot {
            nic_id: "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}".into(),
            friendly_name: "Wi-Fi 2".into(),
            description: "USB Wireless Adapter".into(),
            if_index: 14,
            ipv6_if_index: 14,
            if_type: IF_TYPE_IEEE80211_CONST,
            oper_up: false,
            mac_address: Some("02:00:00:00:00:14".into()),
            ipv4_addrs: Vec::new(),
            dhcp_server_ip: None,
            gateway_ips: Vec::new(),
            dns_servers_v4: Vec::new(),
            ipv4_metric: 50,
            ipv6_metric: 50,
            ..AdapterIpSnapshot::default()
        },
    ];
    let default_routes = vec![DefaultRouteEntry {
        if_index: 7,
        next_hop: Ipv4Addr::new(203, 0, 113, 1),
        route_metric: 0,
        interface_metric: 25,
    }];

    // Even with an empty UplinkHint (standalone CLI), lowest-metric default route is protected.
    let protected =
        compute_protected_if_indices(&UplinkHint::default(), None, &default_routes, &adapters);
    assert!(protected.contains(&7));
    assert!(!protected.contains(&14));

    let enriched = enrich_uplink_hint_from_adapters(&UplinkHint::default(), &protected, &adapters);
    assert_eq!(enriched.protected_if_indices, vec![7]);
    assert_eq!(
        enriched.uplink_ipv4_addrs,
        vec![Ipv4Addr::new(203, 0, 113, 10)]
    );
    assert_eq!(
        enriched.uplink_ipv4_subnets,
        vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)]
    );

    // Verify role merging for primary Wi-Fi, secondary Wi-Fi, virtual Wi-Fi, and radio-off NIC.
    let primary_info = merge_wlan_and_ip_interface(
        adapters[0].nic_id.clone(),
        adapters[0].description.clone(),
        WLAN_STATE_CONNECTED,
        true,
        Some(&adapters[0]),
        &protected,
        None,
    );
    assert!(primary_info.is_primary_uplink);
    assert_eq!(primary_info.role, WifiNicRole::UplinkProtected);

    let secondary_info = merge_wlan_and_ip_interface(
        adapters[1].nic_id.clone(),
        adapters[1].description.clone(),
        WLAN_STATE_DISCONNECTED,
        true,
        Some(&adapters[1]),
        &protected,
        None,
    );
    assert!(!secondary_info.is_primary_uplink);
    assert_eq!(secondary_info.role, WifiNicRole::Eligible);

    let virt_info = merge_wlan_and_ip_interface(
        "{CCCCCCCC-CCCC-CCCC-CCCC-CCCCCCCCCCCC}".into(),
        "Microsoft Wi-Fi Direct Virtual Adapter".into(),
        WLAN_STATE_DISCONNECTED,
        true,
        None,
        &protected,
        None,
    );
    assert_eq!(virt_info.role, WifiNicRole::VirtualIgnored);

    let off_info = merge_wlan_and_ip_interface(
        adapters[1].nic_id.clone(),
        adapters[1].description.clone(),
        WLAN_STATE_NOT_READY,
        false,
        Some(&adapters[1]),
        &protected,
        None,
    );
    assert_eq!(off_info.role, WifiNicRole::PoweredOff);
}

#[test]
fn compute_protected_if_indices_with_v6_propagates_distinct_v4_v6_indices_and_prefers_lowest_metric()
 {
    use std::net::Ipv6Addr;

    let adapters = vec![
        AdapterIpSnapshot {
            nic_id: "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}".into(),
            friendly_name: "Wi-Fi".into(),
            description: "Primary Wireless Adapter".into(),
            if_index: 7,
            ipv6_if_index: 27,
            if_type: IF_TYPE_IEEE80211_CONST,
            oper_up: true,
            mac_address: Some("02:00:00:00:00:07".into()),
            ipv4_addrs: Vec::new(),
            dhcp_server_ip: None,
            gateway_ips: Vec::new(),
            dns_servers_v4: Vec::new(),
            ipv4_metric: 25,
            ipv6_metric: 25,
            ..AdapterIpSnapshot::default()
        },
        AdapterIpSnapshot {
            nic_id: "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}".into(),
            friendly_name: "Wi-Fi 2".into(),
            description: "USB Wireless Adapter".into(),
            if_index: 14,
            ipv6_if_index: 34,
            if_type: IF_TYPE_IEEE80211_CONST,
            oper_up: true,
            mac_address: Some("02:00:00:00:00:14".into()),
            ipv4_addrs: Vec::new(),
            dhcp_server_ip: None,
            gateway_ips: Vec::new(),
            dns_servers_v4: Vec::new(),
            ipv4_metric: 50,
            ipv6_metric: 50,
            ..AdapterIpSnapshot::default()
        },
    ];
    let v6_routes = vec![
        DefaultRouteV6Entry {
            if_index: 27,
            next_hop: "fe80::1".parse::<Ipv6Addr>().unwrap(),
            route_metric: 0,
            interface_metric: 25,
        },
        DefaultRouteV6Entry {
            if_index: 34,
            next_hop: "fe80::2".parse::<Ipv6Addr>().unwrap(),
            route_metric: 0,
            interface_metric: 50,
        },
    ];
    let protected = compute_protected_if_indices_with_v6(
        &UplinkHint::default(),
        None,
        &[],
        &v6_routes,
        &adapters,
    );
    assert!(
        protected.contains(&27),
        "IPv6 default-route index must be protected"
    );
    assert!(
        protected.contains(&7),
        "IPv4 index of the same adapter must inherit protection"
    );
    assert!(!protected.contains(&14));
    assert!(!protected.contains(&34));
}

#[test]
fn select_best_dhcp_ipv4_skips_apipa_and_loopback() {
    let addrs = vec![
        Ipv4CidrSerde {
            addr: Ipv4Addr::new(169, 254, 10, 20),
            prefix_len: 16,
        },
        Ipv4CidrSerde {
            addr: Ipv4Addr::LOCALHOST,
            prefix_len: 8,
        },
        Ipv4CidrSerde {
            addr: Ipv4Addr::new(198, 51, 100, 42),
            prefix_len: 24,
        },
    ];
    assert_eq!(
        select_best_dhcp_ipv4(&addrs),
        Some(Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 42), 24))
    );
    assert_eq!(select_best_dhcp_ipv4(&addrs[..2]), None);
}

#[test]
fn route_dns_audit_detects_clean_cycle_and_flags_pollution_or_unrestored_state() {
    let base_ip = WindowsIpInterfaceSnapshot {
        use_automatic_metric: true,
        metric: 35,
        disable_default_routes: false,
    };
    let base_dns = WindowsDnsSnapshot {
        domain: None,
        name_server: Some(String::new()),
        search_list: None,
        registration_enabled: 1,
        register_adapter_name: 0,
        enable_llmnr: 1,
        query_adapter_name: 1,
        profile_name_server: None,
    };
    let baseline = HostNetAuditPoint {
        secondary_if_index: 14,
        secondary_ip_interface: Some(base_ip),
        secondary_dns_settings: Some(base_dns),
        secondary_dns_servers_v4: Vec::new(),
        secondary_ipv4_addrs: Vec::new(),
        default_routes: vec![DefaultRouteEntry {
            if_index: 7,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        }],
        primary_dns_servers_v4: vec![Ipv4Addr::new(203, 0, 113, 53)],
        restore_file_exists: false,
    };
    let during_clean = HostNetAuditPoint {
        secondary_ip_interface: Some(isolated_ip_interface_target()),
        secondary_dns_settings: Some(isolated_dns_target()),
        secondary_ipv4_addrs: vec![Ipv4CidrSerde {
            addr: Ipv4Addr::new(198, 51, 100, 20),
            prefix_len: 24,
        }],
        restore_file_exists: true,
        ..baseline.clone()
    };
    let clean = evaluate_route_dns_audit(&baseline, Some(&during_clean), &baseline);
    assert!(!clean.default_route_polluted);
    assert!(!clean.dns_polluted);
    assert!(clean.restored_to_baseline);
    assert!(clean.findings.is_empty());

    let mut during_dirty = during_clean;
    during_dirty.default_routes.push(DefaultRouteEntry {
        if_index: 14,
        next_hop: Ipv4Addr::new(198, 51, 100, 1),
        route_metric: 0,
        interface_metric: 9999,
    });
    during_dirty
        .secondary_dns_servers_v4
        .push(Ipv4Addr::new(198, 51, 100, 1));
    let mut after_dirty = baseline.clone();
    after_dirty.restore_file_exists = true;
    let dirty = evaluate_route_dns_audit(&baseline, Some(&during_dirty), &after_dirty);
    assert!(dirty.default_route_polluted);
    assert!(dirty.dns_polluted);
    assert!(!dirty.restored_to_baseline);
    assert!(dirty.findings.len() >= 3);
}

fn find_quarantined_restore_files(dir: &Path) -> Vec<PathBuf> {
    let prefix = format!("{WIFI_NIC_RESTORE_FILE}.corrupt.");
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    found.sort();
    found
}

#[test]
fn corrupt_restore_file_is_quarantined_preserving_permissions_and_allows_continued_operations() {
    let dir = std::env::temp_dir().join(format!("lp-win-w08-corrupt-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let store = WindowsNicRestoreStore::new(&dir);
    let guid = "{11111111-2222-3333-4444-555555555555}";

    // 1. Truncated / invalid JSON is strictly rejected by `get`, and quarantined with explicit
    //    corruption status by `load_with_corrupt_status`.
    fs::write(store.file_path(), b"{corrupt json").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(store.file_path(), fs::Permissions::from_mode(0o600)).unwrap();
    }

    assert!(
        store.get(guid).is_err(),
        "strict read-only get() must not silently swallow corrupt restore file"
    );
    let loaded = store
        .load_with_corrupt_status()
        .expect("load_with_corrupt_status should quarantine corrupt restore file and report it");
    assert!(loaded.file.entries.is_empty());
    assert!(loaded.newly_quarantined_reason.is_some());
    assert!(loaded.has_corrupt_restore_evidence());
    assert_eq!(loaded.quarantined_corrupt_files.len(), 1);
    assert!(!store.exists());
    let quarantined = find_quarantined_restore_files(&dir);
    assert_eq!(quarantined.len(), 1);
    assert_eq!(fs::read(&quarantined[0]).unwrap(), b"{corrupt json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::symlink_metadata(&quarantined[0])
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "quarantined file permissions must not widen");
    }

    // 2. Unsupported schema version with stricter 0o400 mode is quarantined without widening,
    //    and subsequent connect (`record_if_absent`) + `remove` succeed cleanly.
    fs::write(store.file_path(), br#"{"version":99,"entries":{}}"#).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(store.file_path(), fs::Permissions::from_mode(0o400)).unwrap();
    }

    let entry = sample_entry(guid, 12);
    assert!(
        store
            .record_if_absent(entry.clone())
            .expect("record_if_absent should quarantine bad version and continue")
    );
    assert!(store.exists());
    assert_eq!(store.get(guid).unwrap(), Some(entry.clone()));

    let quarantined_after = find_quarantined_restore_files(&dir);
    assert_eq!(quarantined_after.len(), 2);
    let second = quarantined_after
        .iter()
        .find(|p| **p != quarantined[0])
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::symlink_metadata(second).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o400, "stricter 0o400 mode must not be widened");
    }

    assert_eq!(store.remove(guid).unwrap(), Some(entry));
    assert!(!store.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn corrupt_restore_file_rejects_symlink_and_errors_when_quarantine_fails() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = std::env::temp_dir().join(format!("lp-win-w08-fail-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let store = WindowsNicRestoreStore::new(&dir);

    // 1. Symlink at restore path must be rejected without renaming.
    let target = dir.join("other.json");
    fs::write(&target, b"{corrupt").unwrap();
    symlink(&target, store.file_path()).unwrap();
    assert!(store.load_with_corrupt_status().is_err());
    assert!(
        fs::symlink_metadata(store.file_path())
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(find_quarantined_restore_files(&dir).is_empty());
    fs::remove_file(store.file_path()).unwrap();
    fs::remove_file(&target).unwrap();

    // 2. When the directory is read-only so rename fails (non-root), error is surfaced.
    let is_root = crate::service::linux::current_euid().is_some_and(|u| u == 0);
    if !is_root {
        fs::write(store.file_path(), b"{corrupt").unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        let res = store.load_with_corrupt_status();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(res.is_err(), "quarantine rename failure must return Err");
        assert!(store.exists());
    }

    let _ = fs::remove_dir_all(&dir);
}
