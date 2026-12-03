use super::*;
use lp_agent_proto::{AdapterCapability, JobPhase, TransportCapability};

fn bt_cap_1() -> AgentCapabilities {
    AgentCapabilities {
        total_max_concurrent: Some(8),
        transports: vec![
            TransportCapability {
                transport: TransportKind::Usb,
                max_concurrent: None,
                adapters: Vec::new(),
            },
            TransportCapability {
                transport: TransportKind::BtClassic,
                max_concurrent: Some(1),
                adapters: vec![AdapterCapability {
                    adapter_id: "hci0".into(),
                    max_concurrent: Some(1),
                }],
            },
        ],
        wifi_direct_status: None,
    }
}

#[test]
fn enforces_bt_cap_projects_agent_busy_and_releases_on_drop_and_job_result() {
    let conc = Arc::new(AgentConcurrency::default());
    conc.register_session("ag1", 1, Some(bt_cap_1()), &[], &HashMap::new());

    let g1 = conc
        .try_acquire(
            "ag1",
            LeaseKind::PrintJob,
            Some("p1"),
            "020000000001",
            TransportKind::BtClassic,
            Some("hci0"),
        )
        .unwrap()
        .expect("guard");

    // p2 on same BT adapter sees agent_busy; p1 itself does not; USB p3 does not.
    assert!(!conc.is_channel_agent_busy(
        "ag1",
        "p1",
        TransportKind::BtClassic,
        "020000000001",
        Some("hci0"),
    ));
    assert!(conc.is_channel_agent_busy(
        "ag1",
        "p2",
        TransportKind::BtClassic,
        "020000000002",
        Some("hci0"),
    ));
    assert!(!conc.is_channel_agent_busy("ag1", "p3", TransportKind::Usb, "04f9-2086-sn-1", None,));
    assert!(
        conc.try_acquire(
            "ag1",
            LeaseKind::PrintJob,
            Some("p2"),
            "020000000002",
            TransportKind::BtClassic,
            Some("hci0"),
        )
        .is_err()
    );

    // Detach on wait timeout keeps BT slot occupied until terminal job.result arrives.
    g1.detach_as_inflight(
        "job-1".into(),
        Some("p1".into()),
        "020000000001".into(),
        TransportKind::BtClassic,
        Some("hci0".into()),
    );
    assert!(conc.is_channel_agent_busy(
        "ag1",
        "p2",
        TransportKind::BtClassic,
        "020000000002",
        Some("hci0"),
    ));
    assert!(conc.on_job_result("ag1", "job-1"));
    assert!(!conc.is_channel_agent_busy(
        "ag1",
        "p2",
        TransportKind::BtClassic,
        "020000000002",
        Some("hci0"),
    ));
}

#[test]
fn rebuilds_reconnected_active_jobs_and_allows_legacy_unlimited_agents() {
    let conc = Arc::new(AgentConcurrency::default());
    let snap = ActiveJobSnapshot {
        job_id: "job-inflight".into(),
        device_key: "020000000001".into(),
        phase: JobPhase::WritingStarted,
        confirmed_pages: 0,
        transmitted_pages: 1,
        total_pages: 2,
        transport: Some(TransportKind::BtClassic),
        adapter_id: Some("hci0".into()),
    };
    conc.register_session("ag1", 2, Some(bt_cap_1()), &[snap], &HashMap::new());
    assert!(conc.is_channel_agent_busy(
        "ag1",
        "p2",
        TransportKind::BtClassic,
        "020000000002",
        Some("hci0"),
    ));
    assert!(conc.on_job_result("ag1", "job-inflight"));
    assert!(!conc.is_channel_agent_busy(
        "ag1",
        "p2",
        TransportKind::BtClassic,
        "020000000002",
        Some("hci0"),
    ));

    // Legacy agent without capabilities is unlimited.
    conc.register_session("ag-legacy", 3, None, &[], &HashMap::new());
    assert!(
        conc.try_acquire(
            "ag-legacy",
            LeaseKind::PrintJob,
            Some("p1"),
            "020000000001",
            TransportKind::BtClassic,
            None,
        )
        .unwrap()
        .is_none()
    );
    assert!(conc.capacity_view("ag-legacy").is_none());
}

#[test]
fn enforces_wifi_direct_per_nic_caps_for_single_and_dual_secondary_nics() {
    let conc = Arc::new(AgentConcurrency::default());
    let single_nic = AgentCapabilities {
        total_max_concurrent: Some(8),
        transports: vec![
            TransportCapability {
                transport: TransportKind::Usb,
                max_concurrent: None,
                adapters: Vec::new(),
            },
            TransportCapability {
                transport: TransportKind::WifiDirect,
                max_concurrent: Some(1),
                adapters: vec![AdapterCapability {
                    adapter_id: "wifi:wlan1".into(),
                    max_concurrent: Some(1),
                }],
            },
        ],
        wifi_direct_status: Some(lp_agent_proto::WifiDirectHostStatus::Ready),
    };
    conc.register_session("ag-wd", 1, Some(single_nic), &[], &HashMap::new());

    let g1 = conc
        .try_acquire(
            "ag-wd",
            LeaseKind::PrintJob,
            Some("wd1"),
            "020000112201",
            TransportKind::WifiDirect,
            Some("wifi:wlan1"),
        )
        .unwrap()
        .expect("single NIC slot");
    assert!(conc.is_channel_agent_busy(
        "ag-wd",
        "wd2",
        TransportKind::WifiDirect,
        "020000112202",
        Some("wifi:wlan1"),
    ));
    assert!(!conc.is_channel_agent_busy(
        "ag-wd",
        "usb1",
        TransportKind::Usb,
        "04f9-2086-sn-1",
        None,
    ));
    assert!(
        conc.try_acquire(
            "ag-wd",
            LeaseKind::PrintJob,
            Some("wd2"),
            "020000112202",
            TransportKind::WifiDirect,
            Some("wifi:wlan1"),
        )
        .is_err()
    );
    drop(g1);
    assert!(!conc.is_channel_agent_busy(
        "ag-wd",
        "wd2",
        TransportKind::WifiDirect,
        "020000112202",
        Some("wifi:wlan1"),
    ));

    // Dual secondary NICs allow two concurrent Wi-Fi Direct jobs with adapter_id = None.
    let dual_nic = AgentCapabilities {
        total_max_concurrent: Some(8),
        transports: vec![TransportCapability {
            transport: TransportKind::WifiDirect,
            max_concurrent: Some(2),
            adapters: vec![
                AdapterCapability {
                    adapter_id: "wifi:wlan1".into(),
                    max_concurrent: Some(1),
                },
                AdapterCapability {
                    adapter_id: "wifi:wlan2".into(),
                    max_concurrent: Some(1),
                },
            ],
        }],
        wifi_direct_status: Some(lp_agent_proto::WifiDirectHostStatus::Ready),
    };
    conc.update_capabilities("ag-wd", 1, dual_nic);
    let _g_a = conc
        .try_acquire(
            "ag-wd",
            LeaseKind::PrintJob,
            Some("wd1"),
            "020000112201",
            TransportKind::WifiDirect,
            None,
        )
        .unwrap()
        .expect("first NIC slot");
    let _g_b = conc
        .try_acquire(
            "ag-wd",
            LeaseKind::PrintJob,
            Some("wd2"),
            "020000112202",
            TransportKind::WifiDirect,
            None,
        )
        .unwrap()
        .expect("second NIC slot");
    assert!(conc.is_channel_agent_busy(
        "ag-wd",
        "wd3",
        TransportKind::WifiDirect,
        "020000112203",
        None,
    ));
}
