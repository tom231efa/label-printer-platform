//! Agent-side local concurrency enforcement, dynamic adapter detection, and zero-touch rejection tests.

use super::*;
use crate::{
    bt::{
        BtAdapterInfo,
        mock::{BtReadStep, MockBtClassicBackend, MockBtDevice, epson_ascii_bdc_st_frame},
    },
    catalog::CatalogStore,
    state::WriteJournal,
    usb::mock::MockUsbBackend,
};
use lp_agent_proto::{
    DeviceProbeRequest, EpsonBtClassicPlan, EpsonBtStatusProtocol, EpsonCompletionMode,
    EpsonGroupPlan, ErrorCode, JobDispatch, JobOutcome, TransportKind, TransportPlan,
};
use sha2::{Digest, Sha256};

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn epson_bt_dispatch(job_id: &str, device_key: &str, payload: &[u8]) -> JobDispatch {
    JobDispatch {
        job_id: job_id.to_owned(),
        device_key: device_key.to_owned(),
        transport: TransportKind::BtClassic,
        adapter: "epson_labelworks".to_owned(),
        model: "LW-C410".to_owned(),
        payload_url: format!("/api/agent/jobs/{job_id}/payload"),
        payload_ticket: "ticket".to_owned(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::EpsonBtClassic(EpsonBtClassicPlan {
            groups: vec![EpsonGroupPlan {
                offset: 0,
                len: payload.len(),
                expected_pages: 1,
            }],
            chunk_size: 1_024,
            status_protocol: EpsonBtStatusProtocol::Gen1Q,
            completion_mode: EpsonCompletionMode::StatusMotionOnly,
            post_connect_delay_ms: 0,
            pre_close_delay_ms: 0,
            status_timeout_ms: 500,
            completion_timeout_ms: 1_000,
        }),
    }
}

#[tokio::test(start_paused = true)]
async fn agent_rejects_over_limit_bt_job_and_probe_without_touching_hardware_or_journal() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());

    let mut d1 = MockBtDevice::epson_lw_c410(1);
    d1.summary.connected = true;
    // Slow status response holds the single BT concurrency slot open while job2 & probe2 arrive.
    d1.push_read_step(BtReadStep::DelayData(
        Duration::from_millis(120),
        epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00),
    ));
    d1.push_read(epson_ascii_bdc_st_frame(0x01, 0x00, 0x03, 0x00));
    d1.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let k1 = bt.attach(d1);

    let mut d2 = MockBtDevice::epson_lw_c410(2);
    d2.summary.connected = true;
    d2.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let k2 = bt.attach(d2);

    let journal = Arc::new(WriteJournal::in_memory());
    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        journal.clone(),
        SessionConfig::fast_for_tests(),
    )
    .with_bluetooth(bt.clone());
    let (caps, _) = mgr.refresh_capabilities().await;
    assert_eq!(
        caps.transport(TransportKind::BtClassic)
            .and_then(|t| t.max_concurrent),
        Some(1)
    );
    let _ = mgr.list_bt_devices().await;
    assert_eq!(bt.total_connects(&k2), 0);

    let payload = b"EPSON-BT-JOB".to_vec();
    let j1 = epson_bt_dispatch("job-bt-1", &k1, &payload);
    let j2 = epson_bt_dispatch("job-bt-2", &k2, &payload);

    let mgr1 = mgr.clone();
    let payload1 = payload.clone();
    let h1 = tokio::spawn(async move { mgr1.execute_job(&j1, &payload1, None).await });

    // Wait briefly until job1 has acquired the single BT slot and connected to k1.
    tokio::time::sleep(Duration::from_millis(25)).await;
    assert_eq!(bt.open_count(&k1), 1);

    // Concurrent job on k2 must be rejected with ErrorCode::AgentBusy without connecting or journaling.
    let res2 = mgr.execute_job(&j2, &payload, None).await;
    assert_eq!(res2.outcome, JobOutcome::PreStartFailed);
    assert!(res2.busy);
    assert_eq!(res2.error_code, Some(ErrorCode::AgentBusy));
    assert_eq!(bt.total_connects(&k2), 0);
    assert!(!journal.has_started("job-bt-2"));

    // Concurrent probe on k2 must also be rejected with ErrorCode::AgentBusy without connecting.
    let probe2 = mgr
        .probe(&DeviceProbeRequest {
            device_key: k2.clone(),
            transport: TransportKind::BtClassic,
            adapter: Some("epson_labelworks".into()),
            model: Some("LW-C410".into()),
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(!probe2.ok);
    assert_eq!(probe2.error_code, Some(ErrorCode::AgentBusy));
    assert_eq!(bt.total_connects(&k2), 0);

    // Discovery scan while slot is full must NOT touch an unverified second BT device or set cooldown.
    let mut d3 = MockBtDevice::epson_lw_c410(3);
    d3.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let k3 = bt.attach(d3);
    let during = mgr.list_bt_devices().await;
    let d3_during = during
        .iter()
        .find(|d| d.summary.device_key == k3)
        .expect("d3 listed");
    assert!(!d3_during.online);
    assert_eq!(bt.total_connects(&k3), 0);

    // Wait for job1 to finish cleanly and release slot.
    let res1 = h1.await.unwrap();
    assert_eq!(res1.outcome, JobOutcome::Completed);
    assert_eq!(bt.max_observed_concurrent_connections(), 1);

    // Immediately after release, d3 is reachable on the very next scan (no cooldown lock-out).
    let after = mgr.list_bt_devices().await;
    let d3_after = after
        .iter()
        .find(|d| d.summary.device_key == k3)
        .expect("d3 listed");
    assert!(d3_after.online);
    assert_eq!(bt.total_connects(&k3), 1);

    // And probe2 now succeeds cleanly.
    let probe2_after = mgr
        .probe(&DeviceProbeRequest {
            device_key: k2.clone(),
            transport: TransportKind::BtClassic,
            adapter: Some("epson_labelworks".into()),
            model: Some("LW-C410".into()),
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe2_after.ok);
}

#[tokio::test]
async fn agent_dynamically_refreshes_capabilities_when_bt_adapters_change() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());
    bt.set_adapters(vec![BtAdapterInfo {
        adapter_id: "hci0".into(),
        address: Some("02:00:00:00:00:01".into()),
        powered: true,
    }]);

    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_bluetooth(bt.clone());

    let (caps1, _) = mgr.refresh_capabilities().await;
    assert_eq!(
        caps1
            .transport(TransportKind::BtClassic)
            .unwrap()
            .max_concurrent,
        Some(1)
    );
    let (_, changed_same) = mgr.refresh_capabilities().await;
    assert!(!changed_same);

    // Plug in a second powered Bluetooth dongle.
    bt.set_adapters(vec![
        BtAdapterInfo {
            adapter_id: "hci0".into(),
            address: Some("02:00:00:00:00:01".into()),
            powered: true,
        },
        BtAdapterInfo {
            adapter_id: "hci1".into(),
            address: Some("02:00:00:00:00:02".into()),
            powered: true,
        },
    ]);
    let (caps2, changed) = mgr.refresh_capabilities().await;
    assert!(changed);
    let bt_cap = caps2.transport(TransportKind::BtClassic).unwrap();
    assert_eq!(bt_cap.adapters.len(), 2);
    if !cfg!(windows) {
        assert_eq!(bt_cap.max_concurrent, Some(2));
    }

    // Power off all BT adapters -> bt_classic omitted from capabilities.
    bt.set_adapters(Vec::new());
    let (caps3, changed3) = mgr.refresh_capabilities().await;
    assert!(changed3);
    assert!(caps3.transport(TransportKind::BtClassic).is_none());
}
