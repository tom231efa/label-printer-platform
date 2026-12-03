//! Regression tests for B8 (selection protocol state) and S3 (redacting deselected device keys
//! and raw status bytes in `AgentHello.recent_outcomes`).

use crate::{
    catalog::CatalogStore,
    selection::{SelectedDeviceEntry, SelectedDevicesStore},
    session::{DeviceManager, SessionConfig},
    state::WriteJournal,
    usb::mock::MockUsbBackend,
};
use lp_agent_proto::{JobOutcome, RecentJobOutcome, TransportKind};
use std::sync::Arc;

#[test]
fn s3_recent_outcomes_redacts_deselected_device_key_and_raw_status() {
    let journal = Arc::new(WriteJournal::in_memory());
    let selected_key = "04f9-2086-sn-SEL1";
    let deselected_key = "04f9-2086-sn-OLD9";

    journal
        .record_outcome(RecentJobOutcome {
            job_id: "job-selected".into(),
            transport: Some(TransportKind::Usb),
            device_key: selected_key.into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 2,
            transmitted_pages: Some(2),
            total_pages: 2,
            message: None,
            final_raw_status_b64: Some("QUJDRA==".into()),
            finished_at: 1_700_000_001,
        })
        .unwrap();
    journal
        .record_outcome(RecentJobOutcome {
            job_id: "job-deselected".into(),
            transport: Some(TransportKind::Usb),
            device_key: deselected_key.into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            message: Some("已完成".into()),
            final_raw_status_b64: Some("U0VDUkVU".into()),
            finished_at: 1_700_000_002,
        })
        .unwrap();

    let store = Arc::new(SelectedDevicesStore::in_memory(vec![SelectedDeviceEntry {
        transport: TransportKind::Usb,
        device_key: selected_key.into(),
        model: Some("PT-P950NW".into()),
        label: Some("SEL1".into()),

        identity: Default::default(),
    }]));

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        journal,
        SessionConfig::default(),
    )
    .with_selection_store(store);

    let outcomes = mgr.recent_job_outcomes();
    assert_eq!(outcomes.len(), 2);

    let sel = outcomes
        .iter()
        .find(|o| o.job_id == "job-selected")
        .unwrap();
    assert_eq!(sel.device_key, selected_key);
    assert_eq!(sel.final_raw_status_b64.as_deref(), Some("QUJDRA=="));

    let desel = outcomes
        .iter()
        .find(|o| o.job_id == "job-deselected")
        .unwrap();
    assert_eq!(
        desel.device_key, "",
        "deselected device_key must not leak in AgentHello.recent_outcomes"
    );
    assert_eq!(
        desel.final_raw_status_b64, None,
        "deselected final_raw_status_b64 must not leak in AgentHello.recent_outcomes"
    );
    assert_eq!(
        desel.transport, None,
        "deselected transport must not leak in AgentHello.recent_outcomes"
    );
    assert_eq!(
        desel.message, None,
        "deselected free-text message must not leak in AgentHello.recent_outcomes"
    );
    assert_eq!(desel.outcome, JobOutcome::Completed);
    assert_eq!(desel.confirmed_pages, 1);
    assert_eq!(desel.total_pages, 1);
}

#[test]
fn b10_same_key_selected_on_ble_still_redacts_unselected_wifi_and_legacy_records() {
    use lp_agent_proto::{ActiveJobSnapshot, JobPhase};

    let dir = std::env::temp_dir().join(format!("lp-agent-b10-{}", uuid::Uuid::new_v4()));
    let state = crate::state::StateStore::new(dir.clone());
    let journal_write = state.open_journal().unwrap();
    let shared_key = "020000aa0011";

    // Simulate an interrupted Wi-Fi Direct job persisted across restart + a completed Wi-Fi job +
    // a completed BLE job + a legacy record with `transport: None`.
    journal_write
        .mark_writing_started(
            "job-wifi-interrupted",
            TransportKind::WifiDirect,
            shared_key,
            3,
        )
        .unwrap();
    journal_write
        .record_outcome(RecentJobOutcome {
            job_id: "job-wifi-done".into(),
            transport: Some(TransportKind::WifiDirect),
            device_key: shared_key.into(),
            outcome: JobOutcome::Uncertain,
            confirmed_pages: 1,
            transmitted_pages: Some(2),
            total_pages: 3,
            message: Some("SSID DIRECT-SECRET-AP 写入超时".into()),
            final_raw_status_b64: Some("U0VDUkVU".into()),
            finished_at: 1_700_000_010,
        })
        .unwrap();
    journal_write
        .record_outcome(RecentJobOutcome {
            job_id: "job-ble-done".into(),
            transport: Some(TransportKind::Ble),
            device_key: shared_key.into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 2,
            transmitted_pages: Some(2),
            total_pages: 2,
            message: Some("BLE 打印完成".into()),
            final_raw_status_b64: Some("QkxF".into()),
            finished_at: 1_700_000_011,
        })
        .unwrap();
    journal_write
        .record_outcome(RecentJobOutcome {
            job_id: "job-legacy-no-transport".into(),
            transport: None,
            device_key: shared_key.into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            message: Some("旧记录说明".into()),
            final_raw_status_b64: Some("TEVH".into()),
            finished_at: 1_700_000_012,
        })
        .unwrap();

    // Reopen journal as after restart and finalize interrupted write.
    let journal = Arc::new(state.open_journal().unwrap());
    journal.finalize_interrupted_on_startup().unwrap();

    // Only BLE is selected; Wi-Fi Direct with the exact same device_key is NOT selected.
    let store = Arc::new(SelectedDevicesStore::in_memory(vec![SelectedDeviceEntry {
        transport: TransportKind::Ble,
        device_key: shared_key.into(),
        model: Some("PT-P710BT".into()),
        label: Some("BLE-ONLY".into()),

        identity: Default::default(),
    }]));

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        journal,
        SessionConfig::default(),
    )
    .with_selection_store(store);

    // Also attach active jobs on selected BLE vs unselected Wi-Fi Direct with same key.
    mgr.update_active_job(ActiveJobSnapshot {
        job_id: "active-ble".into(),
        device_key: shared_key.into(),
        phase: JobPhase::WritingStarted,
        confirmed_pages: 0,
        transmitted_pages: 1,
        total_pages: 2,
        transport: Some(TransportKind::Ble),
        adapter_id: Some("hci0".into()),
    });
    mgr.update_active_job(ActiveJobSnapshot {
        job_id: "active-wifi".into(),
        device_key: shared_key.into(),
        phase: JobPhase::WritingStarted,
        confirmed_pages: 0,
        transmitted_pages: 1,
        total_pages: 2,
        transport: Some(TransportKind::WifiDirect),
        adapter_id: Some("wlan1".into()),
    });

    let outcomes = mgr.recent_job_outcomes();
    let ble = outcomes
        .iter()
        .find(|o| o.job_id == "job-ble-done")
        .unwrap();
    assert_eq!(ble.transport, Some(TransportKind::Ble));
    assert_eq!(ble.device_key, shared_key);
    assert_eq!(ble.message.as_deref(), Some("BLE 打印完成"));
    assert_eq!(ble.final_raw_status_b64.as_deref(), Some("QkxF"));

    for id in [
        "job-wifi-done",
        "job-wifi-interrupted",
        "job-legacy-no-transport",
    ] {
        let item = outcomes.iter().find(|o| o.job_id == id).unwrap();
        assert_eq!(item.transport, None, "{id} must strip transport");
        assert!(item.device_key.is_empty(), "{id} must strip device_key");
        assert_eq!(
            item.final_raw_status_b64, None,
            "{id} must strip raw status"
        );
        assert_eq!(item.message, None, "{id} must strip free-text message");
        let serialized = serde_json::to_string(item).unwrap();
        assert!(
            !serialized.contains(shared_key),
            "{id} JSON leaked key: {serialized}"
        );
        assert!(
            !serialized.contains("SECRET"),
            "{id} JSON leaked message: {serialized}"
        );
    }

    let active = mgr.active_job_snapshots();
    let active_ble = active.iter().find(|j| j.job_id == "active-ble").unwrap();
    assert_eq!(active_ble.device_key, shared_key);
    assert_eq!(active_ble.transport, Some(TransportKind::Ble));
    let active_wifi = active.iter().find(|j| j.job_id == "active-wifi").unwrap();
    assert!(active_wifi.device_key.is_empty());
    assert_eq!(active_wifi.transport, None);
    assert_eq!(active_wifi.adapter_id, None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b5_agent_lost_selection_file_with_kept_credentials_reports_unknown_over_ws() {
    use crate::{
        client::{ClientConfig, PlatformClient},
        state::{StateStore, StoredCredentials, unix_now},
    };
    use futures_util::{SinkExt, StreamExt};
    use lp_agent_proto::{
        AgentSelectionState, Envelope, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, PROTOCOL_VERSION,
        PlatformWelcome, WS_SUBPROTOCOL,
    };
    use std::time::Duration;
    use tokio::{
        net::TcpListener,
        sync::{mpsc, watch},
        time::timeout,
    };
    use tokio_tungstenite::{
        accept_hdr_async,
        tungstenite::{
            Message,
            handshake::server::{ErrorResponse, Request as ServerReq, Response as ServerResp},
            http::HeaderValue,
        },
    };

    let dir = std::env::temp_dir().join(format!("lp-agent-b5-lost-sel-{}", uuid::Uuid::new_v4()));
    let state_store = StateStore::new(dir.clone());
    let creds = StoredCredentials {
        server_url: String::new(),
        agent_id: "agt-lost-sel".into(),
        agent_token: "tok-lost-sel".into(),
        ws_path: None,
        ca_cert_path: None,
        allow_insecure_lan: true,
    };
    state_store.save_credentials(&creds).unwrap();
    // Explicitly verify selected_devices.json does NOT exist while credentials.json DOES exist.
    assert!(state_store.credentials_path().exists());
    assert!(!dir.join(crate::selection::SELECTED_DEVICES_FILE).exists());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel::<Envelope>();
    let srv = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)]
        let cb = |_req: &ServerReq, mut resp: ServerResp| -> Result<ServerResp, ErrorResponse> {
            resp.headers_mut().insert(
                "Sec-WebSocket-Protocol",
                HeaderValue::from_static(WS_SUBPROTOCOL),
            );
            Ok(resp)
        };
        let ws = accept_hdr_async(stream, cb).await.unwrap();
        let (mut sink, mut stream) = ws.split();
        if let Some(Ok(Message::Text(t))) = stream.next().await {
            let env: Envelope = serde_json::from_str(t.as_str()).unwrap();
            let _ = tx.send(env);
        }
        let welcome = Envelope::new(
            None,
            unix_now(),
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: PROTOCOL_VERSION,
                agent_id: "agt-lost-sel".into(),
                heartbeat_secs: 60,
                idle_timeout_secs: 180,
                catalog_hash: String::new(),
                latest_agent_version: None,
                min_recommended_agent_version: None,
                features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
            }),
        );
        sink.send(Message::Text(
            serde_json::to_string(&welcome).unwrap().into(),
        ))
        .await
        .unwrap();
        while let Some(Ok(Message::Text(t))) = stream.next().await {
            if let Ok(env) = serde_json::from_str::<Envelope>(t.as_str()) {
                let _ = tx.send(env);
            }
        }
    });

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_selection_state_dir(&dir);
    let mut cfg_creds = creds;
    cfg_creds.server_url = format!("http://{addr}");
    let client = PlatformClient::new(ClientConfig::from_credentials(cfg_creds), mgr).unwrap();
    let (stop_tx, stop_rx) = watch::channel(false);
    let task = tokio::spawn(async move { client.run(stop_rx).await });

    let mut saw_hello = false;
    let mut saw_snap = false;
    let mut saw_inv = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && !(saw_hello && saw_snap && saw_inv) {
        if let Ok(Some(env)) = timeout(Duration::from_millis(200), rx.recv()).await {
            match env.payload {
                MessageBody::AgentHello(_) => {
                    saw_hello = true;
                }
                MessageBody::AgentSelectionSnapshot(snap) => {
                    assert_eq!(snap.selection, AgentSelectionState::Unknown);
                    assert_eq!(snap.selection_version, 0);
                    assert!(snap.pending_cancellations.is_empty());
                    saw_snap = true;
                }
                MessageBody::AgentInventory(inv) => {
                    assert!(inv.devices.is_empty());
                    saw_inv = true;
                }
                _ => {}
            }
        }
    }
    assert!(saw_hello && saw_snap && saw_inv);

    let _ = stop_tx.send(true);
    let _ = timeout(Duration::from_secs(3), task).await;
    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b6_selection_persists_device_identity_and_blocks_swapped_device_on_report_and_probe() {
    use crate::usb::mock::MockUsbDevice;
    use lp_agent_proto::{DeviceProbeRequest, ErrorCode, USB_CLASS_PRINTER, VENDOR_BROTHER};

    let dir = std::env::temp_dir().join(format!("lp-agent-b6-id-{}", uuid::Uuid::new_v4()));
    let store = Arc::new(SelectedDevicesStore::open(&dir).unwrap());

    // Simulate selecting a port-path-keyed PT-P950NW with serial SN-ORIG.
    let shared_key = "04f9-2086-path-1-1";
    let mut orig = MockUsbDevice::brother_pt_p950nw("SN-ORIG");
    orig.summary.device_key = shared_key.into();
    let usb_orig = Arc::new(MockUsbBackend::new());
    usb_orig.attach(orig);
    let tmp_mgr = DeviceManager::new(
        usb_orig,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    );
    let discovered = tmp_mgr.list_all_discovered_devices().await.unwrap();
    assert_eq!(discovered.len(), 1);
    store
        .replace_all(vec![SelectedDeviceEntry::from_reported(&discovered[0])])
        .unwrap();

    // Reopen from disk and confirm identity fields persisted.
    let reopened = Arc::new(SelectedDevicesStore::open(&dir).unwrap());
    let entry = reopened.entry_for(TransportKind::Usb, shared_key).unwrap();
    assert_eq!(entry.identity.model.as_deref(), Some("PT-P950NW"));
    assert_eq!(entry.identity.serial.as_deref(), Some("SN-ORIG"));
    assert_eq!(entry.identity.adapter.as_deref(), Some("brother_raster"));

    // Now swap a different printer onto the same USB port (same key, different serial/model).
    let mut swapped = MockUsbDevice::brother_pt_p950nw("SN-SPOOF");
    swapped.summary.device_key = shared_key.into();
    swapped.summary.vid = VENDOR_BROTHER;
    swapped.summary.pid = 0x2086;
    swapped.summary.interface_class = USB_CLASS_PRINTER;
    let usb_swapped = Arc::new(MockUsbBackend::new());
    usb_swapped.attach(swapped);

    let mgr = DeviceManager::new(
        usb_swapped,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_selection_store(reopened);

    let inv = mgr.inventory().await.unwrap();
    assert!(
        inv.devices.is_empty(),
        "swapped device with conflicting serial must NOT be reported under selected key"
    );

    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: shared_key.into(),
            transport: TransportKind::Usb,
            timeout_ms: Some(2000),
            adapter: None,
            model: None,
            no_connect: false,
        })
        .await;
    assert!(!probe.ok);
    assert_eq!(
        probe.error_code,
        Some(ErrorCode::ModelMismatch),
        "probe targeting swapped device must fail with ModelMismatch, got {probe:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn b7_rejected_secret_store_open_device_rpc_must_not_return_ok() {
    use crate::wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::WIFI_SECRETS_FILE,
    };
    use lp_agent_proto::{
        SecretPassphrase, WifiSetCredentialRequest, build_wifi_direct_device_key,
    };
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("lp-agent-b7-rpc-{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let secret_path = dir.join(WIFI_SECRETS_FILE);
    std::fs::write(&secret_path, br#"{"version":2,"entries":{},"devices":{}}"#).unwrap();
    std::fs::set_permissions(&secret_path, std::fs::Permissions::from_mode(0o644)).unwrap();

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ap = MockWifiAp::brother_vc500w(1, "5678");
    let ssid = ap.ssid.clone();
    let key = build_wifi_direct_device_key(ap.bssid.as_deref(), &ssid).unwrap();
    mock_wifi.add_ap(ap);

    let store = Arc::new(SelectedDevicesStore::in_memory(vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: key.clone(),
        model: Some("VC-500W".into()),
        label: Some(ssid.clone()),
        identity: Default::default(),
    }]));

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_selection_store(store)
    .with_wifi_state_dir(Arc::new(mock_wifi), &dir);
    mgr.set_wifi_feature_active(true);
    mgr.set_wifi_uplink_hint(hint);

    // Open network (empty password, verify=false) commits via `commit_verified_wifi_identity` on
    // a rejected store: MUST return ok=false rather than swallowing persistence error!
    let res = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: key,
            ssid,
            password: SecretPassphrase::new(String::new()),
            verify: false,
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
        })
        .await;
    assert!(
        !res.ok,
        "wifi_set_credential on rejected secret store must NOT return ok=true: {res:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Blocker 1 regression (Review Example 3):
/// After an operator deselects USB (writing a pending cancellation on disk) and an old foreground
/// `PlatformClient` / `DeviceManager` opens the state dir with that pending cancellation in memory,
/// a subsequent `lp-agent setup` run re-selects USB on disk (clearing the pending cancellation).
/// The old foreground instance MUST immediately read the fresh disk snapshot under lock:
/// `pending_selection_cancellations()` is 0, and over a real loopback WebSocket connection it
/// sends ONLY the fresh `AgentSelectionSnapshot` (with 0 USB cancellations) before `AgentInventory`.
#[tokio::test]
async fn r4_b1_old_foreground_instance_reloads_disk_and_never_resends_cleared_cancellation() {
    use crate::{
        ble::unsupported::UnsupportedBleBackend,
        bt::mock::{MockBtClassicBackend, MockBtDevice},
        cli::{
            setup::{SetupContext, SetupOptions, run_setup_with},
            setup_io::SetupIo,
            setup_service::SetupServiceController,
        },
        client::{ClientConfig, PlatformClient},
        state::{StateStore, StoredCredentials, unix_now},
        usb::mock::MockUsbDevice,
        wifi::mock::MockWifiDirectBackend,
    };
    use futures_util::{SinkExt, StreamExt};
    use lp_agent_proto::{
        Envelope, MessageBody, PROTOCOL_VERSION, PlatformWelcome, WS_SUBPROTOCOL,
    };
    use std::{net::SocketAddr, path::Path, time::Duration};
    use tokio::{
        net::TcpListener,
        sync::{mpsc, watch},
        time::timeout,
    };
    use tokio_tungstenite::{
        accept_hdr_async,
        tungstenite::{
            Message,
            handshake::server::{ErrorResponse, Request as ServerReq, Response as ServerResp},
            http::HeaderValue,
        },
    };

    struct NonTtyIo;
    impl SetupIo for NonTtyIo {
        fn is_tty(&self) -> bool {
            false
        }
        fn write_line(&mut self, _: &str) {}
        fn write_prompt(&mut self, _: &str) {}
        fn read_line(&mut self) -> anyhow::Result<Option<String>> {
            Ok(None)
        }
        fn read_secret(&mut self) -> anyhow::Result<Option<String>> {
            Ok(None)
        }
    }
    struct IdleSvc;
    impl SetupServiceController for IdleSvc {
        fn ensure_privileged(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn is_running(&self) -> anyhow::Result<bool> {
            Ok(false)
        }
        fn stop_if_running(&self) -> anyhow::Result<bool> {
            Ok(false)
        }
        fn start_existing(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn install_and_start(&self, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
    }

    let _log_lock = crate::logging::test_global_logger_lock().lock().await;
    let dir = std::env::temp_dir().join(format!("lp-agent-r4-oldinst-{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);
    let state_store = StateStore::new(dir.clone());
    let creds = StoredCredentials {
        server_url: "http://127.0.0.1:1".into(),
        agent_id: "agt-r4-oldinst".into(),
        agent_token: "tok-r4-oldinst".into(),
        ws_path: None,
        ca_cert_path: None,
        allow_insecure_lan: true,
    };
    state_store.save_credentials(&creds).unwrap();

    let usb = Arc::new(MockUsbBackend::new());
    let usb_dev = MockUsbDevice::brother_pt_p950nw("OLDINST1");
    let usb_key = usb_dev.summary.device_key.clone();
    usb.attach(usb_dev);
    let bt = Arc::new(MockBtClassicBackend::new());
    let bt_dev = MockBtDevice::brother_pt_p300bt(1);
    let bt_key = bt_dev.summary.device_key.clone();
    let _ = bt.attach(bt_dev);
    let ble = Arc::new(UnsupportedBleBackend);
    let (wifi_backend, uplink_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let wifi: Arc<dyn crate::wifi::WifiDirectBackend> = Arc::new(wifi_backend);

    let make_ctx = || SetupContext {
        usb: usb.clone(),
        bt: bt.clone(),
        ble: ble.clone(),
        wifi: wifi.clone(),
        wifi_uplink_hint: Some(uplink_hint.clone()),
    };
    let svc = IdleSvc;

    // 1. Setup selects both USB and BT.
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            select_all: true,
            no_service: true,
            ..Default::default()
        },
        make_ctx(),
        &mut NonTtyIo,
        &svc,
    )
    .await
    .unwrap();

    // 2. Setup deselects USB (keeping BT) -> disk now holds 1 unacknowledged cancellation for USB.
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            deselect: vec![usb_key.clone()],
            no_service: true,
            ..Default::default()
        },
        make_ctx(),
        &mut NonTtyIo,
        &svc,
    )
    .await
    .unwrap();

    // 3. Old foreground instance opens the state dir now, caching the pending USB cancellation.
    let old_mgr = DeviceManager::new(
        usb.clone(),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_bluetooth(bt.clone())
    .with_selection_state_dir(&dir);
    assert_eq!(old_mgr.pending_selection_cancellations().len(), 1);

    // 4. Separate setup invocation re-selects USB -> disk pending cancellations drop to 0.
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            select: vec![usb_key.clone()],
            no_service: true,
            ..Default::default()
        },
        make_ctx(),
        &mut NonTtyIo,
        &svc,
    )
    .await
    .unwrap();

    // Old foreground instance MUST immediately read disk under lock and see 0 pending cancellations.
    assert!(
        old_mgr.pending_selection_cancellations().is_empty(),
        "old instance must reload disk and drop cleared USB cancellation"
    );

    // 5. Connect old foreground PlatformClient over real loopback WebSocket and verify wire frames.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel::<Envelope>();
    let srv = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)]
        let cb = |_req: &ServerReq, mut resp: ServerResp| -> Result<ServerResp, ErrorResponse> {
            resp.headers_mut().insert(
                "Sec-WebSocket-Protocol",
                HeaderValue::from_static(WS_SUBPROTOCOL),
            );
            Ok(resp)
        };
        let ws = accept_hdr_async(stream, cb).await.unwrap();
        let (mut sink, mut stream) = ws.split();
        let hello_raw = match stream.next().await.unwrap().unwrap() {
            Message::Text(t) => t,
            other => panic!("expected hello, got {other:?}"),
        };
        let _ = tx.send(serde_json::from_str::<Envelope>(hello_raw.as_str()).unwrap());
        let welcome = Envelope::new(
            None,
            unix_now(),
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: PROTOCOL_VERSION,
                agent_id: "agt-r4-oldinst".into(),
                heartbeat_secs: 60,
                idle_timeout_secs: 180,
                catalog_hash: String::new(),
                latest_agent_version: None,
                min_recommended_agent_version: None,
                features: vec![],
            }),
        );
        sink.send(Message::Text(
            serde_json::to_string(&welcome).unwrap().into(),
        ))
        .await
        .unwrap();
        while let Some(Ok(Message::Text(t))) = stream.next().await {
            if let Ok(env) = serde_json::from_str::<Envelope>(t.as_str()) {
                let _ = tx.send(env);
            }
        }
    });

    let mut cfg_creds = creds;
    cfg_creds.server_url = format!("http://{addr}");
    let client = PlatformClient::new(ClientConfig::from_credentials(cfg_creds), old_mgr).unwrap();
    let (stop_tx, stop_rx) = watch::channel(false);
    let task = tokio::spawn(async move { client.run(stop_rx).await });

    let mut frame_order = Vec::new();
    let mut saw_snap = false;
    let mut saw_inv = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && !(saw_snap && saw_inv) {
        if let Ok(Some(env)) = timeout(Duration::from_millis(200), rx.recv()).await {
            match env.payload {
                MessageBody::AgentHello(_) => frame_order.push("hello"),
                MessageBody::AgentSelectionSnapshot(snap) => {
                    frame_order.push("snapshot");
                    assert!(snap.selection_version >= 1);
                    assert!(
                        snap.pending_cancellations.is_empty(),
                        "old instance must NEVER resend cleared USB cancellation: {:?}",
                        snap.pending_cancellations
                    );
                    let sel = snap.selection.selected_devices().expect("Known selection");
                    assert!(sel.iter().any(|r| r.device_key == usb_key));
                    assert!(sel.iter().any(|r| r.device_key == bt_key));
                    saw_snap = true;
                }
                MessageBody::AgentInventory(inv) => {
                    frame_order.push("inventory");
                    assert!(inv.devices.iter().any(|d| d.device_key == usb_key));
                    saw_inv = true;
                }
                _ => {}
            }
        }
    }
    assert!(
        saw_snap && saw_inv,
        "expected snapshot and inventory frames"
    );
    assert_eq!(
        frame_order,
        vec!["hello", "snapshot", "inventory"],
        "agent must send hello -> atomic selection_snapshot -> inventory"
    );

    let _ = stop_tx.send(true);
    let _ = timeout(Duration::from_secs(3), task).await;
    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
