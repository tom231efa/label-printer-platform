//! Unit and integration tests for G2 selected-only device reporting and request gating.

use crate::{
    ble::mock::{MockBleBackend, MockBleDevice},
    bt::mock::{MockBtClassicBackend, MockBtDevice},
    catalog::CatalogStore,
    client::{ClientConfig, PlatformClient},
    selection::{SelectedDeviceEntry, SelectedDevicesStore},
    session::{DeviceManager, SessionConfig},
    state::{StoredCredentials, WriteJournal, unix_now},
    usb::{
        UsbHotplugEvent,
        mock::{MockUsbBackend, MockUsbDevice},
    },
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    },
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherUsbPlan, ByteRange, DeviceCancelRequest, DeviceEventKind,
    DeviceProbeRequest, DeviceSettingsOp, DeviceSettingsRequest, DeviceTapeFeedRequest, Envelope,
    ErrorCode, JobDispatch, JobOutcome, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT,
    PROTOCOL_VERSION, PlatformWelcome, SecretPassphrase, SwitchEditorLiteRequest, TransportKind,
    TransportPlan, WS_SUBPROTOCOL, WifiClearCredentialRequest, WifiDisconnectRequest,
    WifiScanRequest, WifiSetCredentialRequest,
};
use std::{net::SocketAddr, sync::Arc, time::Duration};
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

fn ap_key(ap: &MockWifiAp) -> String {
    ap.bssid
        .as_deref()
        .expect("mock AP bssid")
        .replace(':', "")
        .to_ascii_lowercase()
}

#[allow(clippy::type_complexity)]
fn build_mixed_manager(
    selection: SelectedDevicesStore,
) -> (
    DeviceManager,
    Arc<MockUsbBackend>,
    Arc<MockBtClassicBackend>,
    Arc<MockBleBackend>,
    Arc<MockWifiDirectBackend>,
    String,
    String,
    String,
    String,
    String,
    String,
) {
    let usb = Arc::new(MockUsbBackend::new());
    let usb_sel = MockUsbDevice::brother_pt_p950nw("SEL001");
    let usb_sel_key = usb_sel.summary.device_key.clone();
    let usb_unsel = MockUsbDevice::brother_pt_p950nw("UNSEL002");
    let usb_unsel_key = usb_unsel.summary.device_key.clone();
    usb.attach(usb_sel);
    usb.attach(usb_unsel);

    let bt = Arc::new(MockBtClassicBackend::new());
    let bt_sel_key = bt.attach(MockBtDevice::brother_pt_p710bt(0x11));
    let bt_unsel_key = bt.attach(MockBtDevice::brother_pt_p710bt(0x22));

    let ble = Arc::new(MockBleBackend::new());
    let ble_sel_key = ble.attach(MockBleDevice::brother_pt_p320bt(1));

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let wifi_ap_sel = MockWifiAp::brother_vc500w(1, "1111");
    let wifi_sel_key = ap_key(&wifi_ap_sel);
    let wifi_ap_unsel = MockWifiAp::brother_vc500w(2, "2222");
    wifi_raw.add_ap(wifi_ap_sel);
    wifi_raw.add_ap(wifi_ap_unsel);
    wifi_raw.add_ap(MockWifiAp::router(9, "OfficeGuestWiFi"));
    let wifi = Arc::new(wifi_raw);

    let mgr = DeviceManager::new(
        usb.clone(),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_bluetooth(bt.clone())
    .with_ble(ble.clone())
    .with_wifi_backend(
        wifi.clone(),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
    )
    .with_selection_store(Arc::new(selection));
    mgr.set_wifi_uplink_hint(wifi_hint);
    mgr.set_wifi_feature_active(true);

    (
        mgr,
        usb,
        bt,
        ble,
        wifi,
        usb_sel_key,
        usb_unsel_key,
        bt_sel_key,
        bt_unsel_key,
        ble_sel_key,
        wifi_sel_key,
    )
}

#[tokio::test]
async fn g2_empty_selection_reports_zero_devices_and_skips_wifi_scan() {
    let (mgr, _, _, _, wifi, ..) = build_mixed_manager(SelectedDevicesStore::in_memory(Vec::new()));

    assert!(mgr.is_selection_enforced());
    assert!(!mgr.is_selection_configured());
    assert!(!mgr.should_run_bg_wifi_scan());

    // Local unfiltered discovery still sees connected devices (for setup/list).
    let discovered = mgr.list_all_discovered_devices().await.unwrap();
    assert!(discovered.len() >= 5);

    // Reported inventory MUST be empty.
    let inv = mgr.inventory().await.unwrap();
    assert!(inv.devices.is_empty());

    // Wi-Fi scan must not trigger OS scan and must return empty lists.
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: true,
        })
        .await;
    assert!(scan.ok);
    assert!(scan.devices.is_empty());
    assert!(scan.unrecognized_ssids.is_empty());
    assert!(!wifi.nic_snapshot("wlan0").unwrap().touched_by_agent);
}

#[tokio::test]
async fn g2_only_selected_devices_reported_and_unselected_requests_rejected() {
    let probe_usb = MockUsbDevice::brother_pt_p950nw("SEL001")
        .summary
        .device_key;
    let probe_bt = MockBtDevice::brother_pt_p710bt(0x11).summary.device_key;
    let probe_wifi = ap_key(&MockWifiAp::brother_vc500w(1, "1111"));

    let selection = SelectedDevicesStore::in_memory(vec![
        SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: probe_usb.clone(),
            model: Some("PT-P950NW".into()),
            label: None,

            identity: Default::default(),
        },
        SelectedDeviceEntry {
            transport: TransportKind::BtClassic,
            device_key: probe_bt.clone(),
            model: Some("PT-P710BT".into()),
            label: None,

            identity: Default::default(),
        },
        SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: probe_wifi.to_ascii_uppercase(), // verify case-insensitive match
            model: Some("VC-500W".into()),
            label: None,

            identity: Default::default(),
        },
    ]);

    let (
        mgr,
        usb,
        _bt,
        _ble,
        _wifi,
        usb_sel_key,
        usb_unsel_key,
        bt_sel_key,
        bt_unsel_key,
        ble_sel_key,
        wifi_sel_key,
    ) = build_mixed_manager(selection);

    assert!(mgr.is_selection_configured());
    assert!(mgr.should_run_bg_wifi_scan());

    // Wi-Fi scan returns ONLY the selected AP and never leaks unrecognized SSIDs.
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: true,
        })
        .await;
    assert!(scan.ok);
    assert_eq!(scan.devices.len(), 1);
    assert_eq!(
        scan.devices[0].device_key.to_ascii_lowercase(),
        wifi_sel_key
    );
    assert!(scan.unrecognized_ssids.is_empty());

    // Inventory includes ONLY the 3 selected devices (USB + BT + Wi-Fi), omitting unselected USB/BT/BLE/Wi-Fi.
    let inv = mgr.inventory().await.unwrap();
    assert_eq!(inv.devices.len(), 3);
    assert!(inv.devices.iter().any(|d| d.device_key == usb_sel_key));
    assert!(
        inv.devices
            .iter()
            .any(|d| d.device_key.eq_ignore_ascii_case(&bt_sel_key))
    );
    assert!(
        inv.devices
            .iter()
            .any(|d| d.device_key.eq_ignore_ascii_case(&wifi_sel_key))
    );
    assert!(!inv.devices.iter().any(|d| d.device_key == usb_unsel_key));
    assert!(
        !inv.devices
            .iter()
            .any(|d| d.device_key.eq_ignore_ascii_case(&bt_unsel_key))
    );
    assert!(
        !inv.devices
            .iter()
            .any(|d| d.device_key.eq_ignore_ascii_case(&ble_sel_key))
    );

    // Newly plugged unselected USB device is suppressed on hotplug.
    let fresh_unsel = MockUsbDevice::brother_pt_p950nw("FRESH999");
    let fresh_key = fresh_unsel.summary.device_key.clone();
    assert!(
        mgr.hotplug_to_reported_event(UsbHotplugEvent::Attached(Box::new(
            fresh_unsel.summary.clone()
        )))
        .is_none()
    );
    assert!(
        mgr.hotplug_to_reported_event(UsbHotplugEvent::Detached {
            device_key: fresh_key,
        })
        .is_none()
    );

    // Selected USB device detach + re-attach auto-recovers without re-selection.
    let sel_summary = MockUsbDevice::brother_pt_p950nw("SEL001").summary;
    let detach_ev = mgr
        .hotplug_to_reported_event(UsbHotplugEvent::Detached {
            device_key: usb_sel_key.clone(),
        })
        .expect("selected detach reported");
    assert_eq!(detach_ev.kind, DeviceEventKind::Detached);
    usb.detach(&usb_sel_key);
    assert!(
        !mgr.inventory()
            .await
            .unwrap()
            .devices
            .iter()
            .any(|d| d.device_key == usb_sel_key)
    );
    usb.attach(MockUsbDevice::brother_pt_p950nw("SEL001"));
    let reattach_ev = mgr
        .hotplug_to_reported_event(UsbHotplugEvent::Attached(Box::new(sel_summary)))
        .expect("selected re-attach reported");
    assert_eq!(reattach_ev.kind, DeviceEventKind::Attached);
    assert!(
        mgr.inventory()
            .await
            .unwrap()
            .devices
            .iter()
            .any(|d| d.device_key == usb_sel_key)
    );

    // Every platform request targeting an unselected device is rejected with DeviceNotSelected.
    let probe_res = mgr
        .probe(&DeviceProbeRequest {
            device_key: usb_unsel_key.clone(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: None,
            no_connect: false,
        })
        .await;
    assert!(!probe_res.ok);
    assert_eq!(probe_res.error_code, Some(ErrorCode::DeviceNotSelected));

    let job_res = mgr
        .execute_job(
            &JobDispatch {
                job_id: "job-unsel-1".into(),
                device_key: usb_unsel_key.clone(),
                transport: TransportKind::Usb,
                adapter: "brother_pt".into(),
                model: "PT-P950NW".into(),
                payload_url: "http://127.0.0.1/payload".into(),
                payload_ticket: "t".into(),
                payload_sha256: "00".into(),
                payload_bytes: 4,
                total_pages: 1,
                expected_media: None,
                transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
                    pages: vec![ByteRange { offset: 0, len: 4 }],
                    chunk_size: 4096,
                    invalidate_bytes: 0,
                    send_auto_status_enable: false,
                    switch_to_mode_byte: None,
                    restore_mode_byte: None,
                    notify_mode: BrotherNotifyMode::default(),
                    status_timeout_ms: 5000,
                    print_timeout_ms: 5000,
                }),
            },
            &[0x1B, 0x69, 0x53, 0x00],
            None,
        )
        .await;
    assert_eq!(job_res.outcome, JobOutcome::PreStartFailed);
    assert_eq!(job_res.error_code, Some(ErrorCode::DeviceNotSelected));

    let feed_res = mgr
        .tape_feed(&DeviceTapeFeedRequest {
            device_key: usb_unsel_key.clone(),
            transport: TransportKind::Usb,
            model: "LW-Z5000".into(),
            cut: false,
            status_length: 78,
            use_ownership_lock: false,
            ep0_recipient: None,
        })
        .await;
    assert!(!feed_res.ok);
    assert_eq!(feed_res.error_code, Some(ErrorCode::DeviceNotSelected));

    let settings_res = mgr
        .device_settings(&DeviceSettingsRequest {
            device_key: usb_unsel_key.clone(),
            transport: TransportKind::Usb,
            model: "LW-Z5000".into(),
            status_length: 78,
            use_ownership_lock: false,
            ep0_recipient: None,
            op: DeviceSettingsOp::Read { items: Vec::new() },
        })
        .await;
    assert!(!settings_res.ok);
    assert_eq!(settings_res.error_code, Some(ErrorCode::DeviceNotSelected));

    let el_res = mgr
        .switch_editor_lite(&SwitchEditorLiteRequest {
            device_key: usb_unsel_key.clone(),
            timeout_ms: None,
        })
        .await;
    assert!(!el_res.ok);
    assert_eq!(el_res.error_code, Some(ErrorCode::DeviceNotSelected));

    let cancel_res = mgr
        .cancel_device(&DeviceCancelRequest {
            device_key: usb_unsel_key.clone(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: None,
        })
        .await;
    assert!(!cancel_res.ok);
    assert_eq!(cancel_res.error_code, Some(ErrorCode::DeviceNotSelected));

    let wifi_unsel_key = ap_key(&MockWifiAp::brother_vc500w(2, "2222"));
    let set_cred = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: wifi_unsel_key.clone(),
            ssid: "Brother VC-500W 2222".into(),
            password: SecretPassphrase::new(String::new()),
            verify: false,
            adapter: None,
            model: None,
        })
        .await;
    assert!(!set_cred.ok);
    assert_eq!(set_cred.error_code, Some(ErrorCode::DeviceNotSelected));

    let clear_cred = mgr
        .wifi_clear_credential(&WifiClearCredentialRequest {
            device_key: wifi_unsel_key.clone(),
            ssid: "Brother VC-500W 2222".into(),
        })
        .await;
    assert!(!clear_cred.ok);
    assert_eq!(clear_cred.error_code, Some(ErrorCode::DeviceNotSelected));

    let disc = mgr
        .wifi_disconnect(&WifiDisconnectRequest {
            device_key: wifi_unsel_key,
            adapter_id: None,
            ssid: "Brother VC-500W 2222".into(),
        })
        .await;
    assert!(!disc.ok);
    assert_eq!(disc.error_code, Some(ErrorCode::DeviceNotSelected));
}

#[tokio::test]
async fn g2_ws_session_reports_selection_configured_false_and_empty_inventory() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let (inbound_tx, mut inbound_rx) = mpsc::unbounded_channel::<Envelope>();

    let server_task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)]
        let callback =
            |_req: &ServerReq, mut resp: ServerResp| -> Result<ServerResp, ErrorResponse> {
                resp.headers_mut().insert(
                    "Sec-WebSocket-Protocol",
                    HeaderValue::from_static(WS_SUBPROTOCOL),
                );
                Ok(resp)
            };
        let ws = accept_hdr_async(stream, callback).await.unwrap();
        let (mut sink, mut rx) = ws.split();

        let hello_text = match rx.next().await.unwrap().unwrap() {
            Message::Text(t) => t,
            other => panic!("expected hello text, got {other:?}"),
        };
        let hello_env: Envelope = serde_json::from_str(hello_text.as_str()).unwrap();
        let _ = inbound_tx.send(hello_env);

        let welcome = Envelope::new(
            None,
            unix_now(),
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: PROTOCOL_VERSION,
                agent_id: "agt-g2-empty".into(),
                heartbeat_secs: 60,
                idle_timeout_secs: 180,
                catalog_hash: String::new(),
                latest_agent_version: None,
                min_recommended_agent_version: None,
                features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.to_owned()],
            }),
        );
        sink.send(Message::Text(
            serde_json::to_string(&welcome).unwrap().into(),
        ))
        .await
        .unwrap();

        while let Some(Ok(frame)) = rx.next().await {
            if let Message::Text(text) = frame
                && let Ok(env) = serde_json::from_str::<Envelope>(text.as_str())
            {
                let _ = inbound_tx.send(env);
            }
        }
    });

    let (mgr, ..) = build_mixed_manager(SelectedDevicesStore::in_memory(Vec::new()));
    let cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "agt-g2-empty".into(),
        agent_token: "tok-g2-empty".into(),
        ws_path: None,
        ca_cert_path: None,
        allow_insecure_lan: true,
    });
    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    let mut saw_hello = false;
    let mut saw_empty_snap = false;
    let mut saw_empty_inv = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && !(saw_hello && saw_empty_snap && saw_empty_inv)
    {
        if let Ok(Some(env)) = timeout(Duration::from_millis(200), inbound_rx.recv()).await {
            match env.payload {
                MessageBody::AgentHello(_) => {
                    saw_hello = true;
                }
                MessageBody::AgentSelectionSnapshot(snap) => {
                    assert_eq!(snap.selection, lp_agent_proto::AgentSelectionState::Empty);
                    assert!(snap.selection_version >= 1);
                    assert!(snap.pending_cancellations.is_empty());
                    saw_empty_snap = true;
                }
                MessageBody::AgentInventory(inv) => {
                    assert!(inv.devices.is_empty());
                    saw_empty_inv = true;
                }
                _ => {}
            }
        }
    }

    assert!(saw_hello, "expected AgentHello");
    assert!(saw_empty_snap, "expected Empty AgentSelectionSnapshot");
    assert!(saw_empty_inv, "expected empty AgentInventory");

    let _ = shutdown_tx.send(true);
    let _ = timeout(Duration::from_secs(3), client_task).await;
    server_task.abort();
}

#[tokio::test]
async fn g2_editor_lite_switch_persists_new_key_for_selected_usb() {
    let dir = std::env::temp_dir().join(format!("lp-agent-g2-el-{}", uuid::Uuid::new_v4()));
    let usb = Arc::new(MockUsbBackend::new());
    let mut el_dev = MockUsbDevice::brother_editor_lite("EL123");
    let old_key = el_dev.summary.device_key.clone();
    let mut target = MockUsbDevice::brother_pt_p950nw("EL123");
    target.summary.port_path = el_dev.summary.port_path.clone();
    let new_key = target.summary.device_key.clone();
    el_dev.editor_lite_switch_target = Some(Box::new(target));
    usb.attach(el_dev);

    let store = Arc::new(SelectedDevicesStore::open(&dir).unwrap());
    store
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: old_key.clone(),
            model: Some("PT-P950NW".into()),
            label: None,

            identity: Default::default(),
        }])
        .unwrap();

    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_selection_store(store.clone());

    let res = mgr
        .switch_editor_lite(&SwitchEditorLiteRequest {
            device_key: old_key.clone(),
            timeout_ms: Some(3000),
        })
        .await;
    assert!(res.ok, "switch_editor_lite failed: {res:?}");
    assert_eq!(res.new_device_key.as_deref(), Some(new_key.as_str()));

    let reopened = SelectedDevicesStore::open(&dir).unwrap();
    assert!(reopened.is_selected(TransportKind::Usb, &new_key));
    assert!(
        !reopened.is_selected(TransportKind::Usb, &old_key),
        "stale Editor Lite key must be replaced instead of retained"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b7_wifi_control_requests_verify_local_network_identity() {
    use crate::wifi::mock::{MockWifiAp, MockWifiDirectBackend};
    use lp_agent_proto::{SecretPassphrase, WifiSetCredentialRequest};

    let dir = std::env::temp_dir().join(format!("lp-agent-b7-wifi-{}", uuid::Uuid::new_v4()));
    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ap = MockWifiAp::brother_td2350d(1, "11111", "SynthPassOne11");
    let expected_ssid = ap.ssid.clone();
    let expected_key =
        lp_agent_proto::build_wifi_direct_device_key(ap.bssid.as_deref(), &expected_ssid).unwrap();
    wifi_raw.add_ap(ap);

    let store = Arc::new(SelectedDevicesStore::open(&dir).unwrap());
    store
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: expected_key.clone(),
            model: Some("TD-2350D".into()),
            label: Some(expected_ssid.clone()),

            identity: Default::default(),
        }])
        .unwrap();

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_wifi_state_dir(Arc::new(wifi_raw), &dir)
    .with_selection_store(store);
    mgr.set_wifi_feature_active(true);
    mgr.set_wifi_uplink_hint(wifi_hint);

    // Trigger a scan so local wifi_state knows the true SSID for `expected_key`.
    let scan = mgr
        .wifi_scan(&lp_agent_proto::WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok);

    // Platform sends a tampered SSID for the selected device_key -> MUST be rejected.
    let tampered = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: expected_key.clone(),
            ssid: "CorpOfficeWiFi".into(),
            password: SecretPassphrase::new("SynthPassOne11"),
            adapter: Some("brother_tdrj".into()),
            model: Some("TD-2350D".into()),
            verify: false,
        })
        .await;
    assert!(
        !tampered.ok,
        "wifi.set_credential must reject mismatched SSID for selected device_key: {tampered:?}"
    );
    assert!(
        !mgr.wifi_pool().secrets().has(&expected_key),
        "tampered credential must not be stored locally"
    );

    // Matching SSID succeeds; tampered SSID on clear_credential and disconnect is rejected.
    let legit = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: expected_key.clone(),
            ssid: expected_ssid.clone(),
            password: SecretPassphrase::new("SynthPassOne11"),
            adapter: Some("brother_tdrj".into()),
            model: Some("TD-2350D".into()),
            verify: false,
        })
        .await;
    assert!(legit.ok, "matching SSID must succeed: {legit:?}");

    let bad_clear = mgr
        .wifi_clear_credential(&WifiClearCredentialRequest {
            device_key: expected_key.clone(),
            ssid: "CorpOfficeWiFi".into(),
        })
        .await;
    assert!(
        !bad_clear.ok,
        "wifi.clear_credential must reject mismatched SSID"
    );
    assert!(mgr.wifi_pool().secrets().has(&expected_key));

    let bad_disc = mgr
        .wifi_disconnect(&WifiDisconnectRequest {
            device_key: expected_key.clone(),
            adapter_id: None,
            ssid: "CorpOfficeWiFi".into(),
        })
        .await;
    assert!(!bad_disc.ok, "wifi.disconnect must reject mismatched SSID");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b7_editor_lite_coexisting_brother_without_anchor_keeps_old_key_offline() {
    use crate::identify::UsbDeviceSummary;
    use lp_agent_proto::{USB_CLASS_MASS_STORAGE, USB_CLASS_PRINTER, VENDOR_BROTHER};
    use std::path::PathBuf;

    let dir = std::env::temp_dir().join(format!("lp-agent-b7-el-{}", uuid::Uuid::new_v4()));
    let usb = Arc::new(MockUsbBackend::new());

    // An existing unselected Brother printer is already attached on the host.
    let coexisting_other = MockUsbDevice::brother_pt_p950nw("OTHER-BROTHER-1");
    let other_key = coexisting_other.summary.device_key.clone();
    usb.attach(coexisting_other);

    // Selected Brother Editor Lite drive has no serial, no container_id, only virtual drive-F.
    let el_key = "04f9-2000-path-drive-f".to_owned();
    let mut el_drive = MockUsbDevice::new(UsbDeviceSummary {
        device_key: el_key.clone(),
        vid: VENDOR_BROTHER,
        pid: 0x2000,
        interface_class: USB_CLASS_MASS_STORAGE,
        interface_number: 0,
        serial: None,
        port_path: Some("drive-F".into()),
        container_id: None,
        location_warning: None,
        manufacturer_string: Some("Brother".into()),
        product_string: None,
        ieee1284_id: None,
        hardware_id: None,
        mount_path: Some(PathBuf::from(r"F:\")),
    });
    let new_uncorrelated_key = "04f9-2086-sn-UNCORR1".to_owned();
    el_drive.editor_lite_switch_target = Some(Box::new(MockUsbDevice::new(UsbDeviceSummary {
        device_key: new_uncorrelated_key.clone(),
        vid: VENDOR_BROTHER,
        pid: 0x2086,
        interface_class: USB_CLASS_PRINTER,
        interface_number: 0,
        serial: Some("UNCORR1".into()),
        port_path: None,
        container_id: None,
        location_warning: None,
        manufacturer_string: Some("Brother".into()),
        product_string: Some("PT-P950NW".into()),
        ieee1284_id: Some("MFG:Brother;MDL:PT-P950NW;CLS:PRINTER;".into()),
        hardware_id: None,
        mount_path: None,
    })));
    usb.attach(el_drive);

    let store = Arc::new(SelectedDevicesStore::open(&dir).unwrap());
    store
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: el_key.clone(),
            model: Some("Brother 精简模式".into()),
            label: Some("drive-F".into()),

            identity: Default::default(),
        }])
        .unwrap();

    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_selection_store(store);

    let res = mgr
        .switch_editor_lite(&SwitchEditorLiteRequest {
            device_key: el_key.clone(),
            timeout_ms: Some(1000),
        })
        .await;
    assert!(res.ok, "{res:?}");
    assert_eq!(
        res.new_device_key, None,
        "uncorrelated Editor Lite switch must not guess a replacement key"
    );

    let reopened = SelectedDevicesStore::open(&dir).unwrap();
    assert!(
        reopened.is_selected(TransportKind::Usb, &el_key),
        "original key remains selected (offline) until operator re-runs setup"
    );
    assert!(
        !reopened.is_selected(TransportKind::Usb, &other_key),
        "coexisting unselected Brother printer must NEVER be added to selection"
    );
    assert!(
        !reopened.is_selected(TransportKind::Usb, &new_uncorrelated_key),
        "uncorrelated post-switch Brother printer must NEVER be added to selection"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
