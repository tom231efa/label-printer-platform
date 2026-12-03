//! G3 unit & integration tests for LAN+WLAN vs pure-WLAN Wi-Fi Direct gating and dynamic runtime
//! uplink switching (wired -> wireless -> wired and unknown uplink fail-closed).

use super::*;
use crate::{
    catalog::{CatalogStore, load_embedded_catalog},
    client::{ClientConfig, PlatformClient},
    session::{DeviceManager, SessionConfig},
    state::{WriteJournal, unix_now},
    usb::mock::MockUsbBackend,
    wifi::{
        PrimaryUplinkKind,
        mock::{MockWifiAp, MockWifiDirectBackend},
    },
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    CatalogWifiDirectRule, DeviceEventKind, Envelope, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT,
    PROTOCOL_VERSION, PlatformWelcome, TransportKind, WS_SUBPROTOCOL, WifiDirectHostStatus,
    WifiSecurityKind,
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

fn rule_for_model(model: &str) -> CatalogWifiDirectRule {
    load_embedded_catalog()
        .models
        .into_iter()
        .find(|m| m.model == model)
        .and_then(|m| m.wifi_direct)
        .unwrap_or_else(|| panic!("missing wifi_direct rule for {model}"))
}

fn acquire_req<'a>(
    device_key: &'a str,
    ssid: &'a str,
    security: WifiSecurityKind,
    rule: Option<&'a CatalogWifiDirectRule>,
    purpose: WifiAcquirePurpose,
) -> WifiAcquireRequest<'a> {
    WifiAcquireRequest {
        device_key,
        ssid,
        bssid: None,
        security,
        catalog_rule: rule,
        explicit_passphrase: None,
        purpose,
        connect_timeout: Some(Duration::from_secs(5)),
    }
}

#[tokio::test]
async fn g3_all_four_uplink_cases_in_pool() {
    let vc_rule = rule_for_model("VC-500W");

    // Case 1: Wired + Wi-Fi NIC -> Ready
    let (wired, wired_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wired.add_ap(MockWifiAp::brother_vc500w(1, "1111"));
    let wired_pool = WifiConnectionPool::new(
        Arc::new(wired.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        wired_hint,
    );
    assert_eq!(
        wired_pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::Ready
    );
    assert_eq!(wired_pool.scan().await.unwrap().aps.len(), 1);

    // Case 2: Pure WLAN with 2 Wi-Fi NICs (primary + idle secondary) -> WirelessUplinkDisabled,
    // neither NIC touched even if secondary is listed in allowlist.
    let (dual_wifi, dual_hint) = MockWifiDirectBackend::with_wifi_uplink_and_secondary(1);
    dual_wifi.add_ap(MockWifiAp::brother_vc500w(1, "2222"));
    let dual_pool = WifiConnectionPool::new(
        Arc::new(dual_wifi.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig {
            uplink_policy: crate::wifi::uplink::WifiUplinkPolicy {
                allowed_interfaces: vec!["wlan1".into()],
            },
            ..Default::default()
        },
        dual_hint,
    );
    assert_eq!(
        dual_pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled
    );
    assert_eq!(
        dual_pool.scan().await,
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert_eq!(
        dual_pool
            .acquire(acquire_req(
                "020000020001",
                "Brother VC-500W 2222",
                WifiSecurityKind::Open,
                Some(&vc_rule),
                WifiAcquirePurpose::PrintJob,
            ))
            .await
            .err(),
        Some(WifiError::WirelessUplinkDisabled)
    );
    assert!(!dual_wifi.nic_snapshot("wlan0").unwrap().touched_by_agent);
    assert!(!dual_wifi.nic_snapshot("wlan1").unwrap().touched_by_agent);

    // Case 3: Wired with NO Wi-Fi NIC -> NoDedicatedNic
    let (no_nic, no_nic_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(0);
    let no_nic_pool = WifiConnectionPool::new(
        Arc::new(no_nic),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        no_nic_hint,
    );
    assert_eq!(
        no_nic_pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::NoDedicatedNic
    );
    assert_eq!(no_nic_pool.scan().await, Err(WifiError::NoDedicatedNic));

    // Case 4: Unknown uplink (fail closed) -> UplinkUnknown, secondary NIC untouched.
    let (unk, unk_hint) = MockWifiDirectBackend::with_unknown_uplink_and_secondary(1);
    unk.add_ap(MockWifiAp::brother_vc500w(1, "3333"));
    let unk_pool = WifiConnectionPool::new(
        Arc::new(unk.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        unk_hint,
    );
    assert_eq!(
        unk_pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::UplinkUnknown
    );
    assert_eq!(unk_pool.scan().await, Err(WifiError::UplinkUnknown));
    assert_eq!(
        unk_pool
            .acquire(acquire_req(
                "020000020001",
                "Brother VC-500W 3333",
                WifiSecurityKind::Open,
                Some(&vc_rule),
                WifiAcquirePurpose::PrintJob,
            ))
            .await
            .err(),
        Some(WifiError::UplinkUnknown)
    );
    assert!(!unk.nic_snapshot("wlan0").unwrap().touched_by_agent);
}

#[tokio::test]
async fn g3_pool_runtime_switch_tears_down_sticky_and_active_guard_cannot_reenter_sticky() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_vc500w(1, "4444"));
    let vc_rule = rule_for_model("VC-500W");
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    // Hold an active lease when uplink suddenly switches to wireless.
    let active_guard = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 4444",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert!(pool.is_device_connected("020000020001"));

    backend.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let disconnected = pool.enforce_uplink_disabled().await;
    assert_eq!(disconnected, vec!["020000020001".to_owned()]);
    assert!(!pool.is_device_connected("020000020001"));
    assert!(backend.all_nics_clean());

    // Finishing the superseded active guard must NOT re-enter StickyIdle.
    active_guard.finish().await;
    assert!(!pool.is_device_connected("020000020001"));
    assert_eq!(
        pool.acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 4444",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .err(),
        Some(WifiError::WirelessUplinkDisabled)
    );

    // Switch back to wired -> automatically re-opens and connects again.
    backend.set_primary_uplink(PrimaryUplinkKind::Wired);
    let recovered = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 4444",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    recovered.finish().await;
    pool.disconnect_all_and_restore().await.unwrap();
}

async fn start_mock_ws_server() -> (SocketAddr, mpsc::UnboundedReceiver<Envelope>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (in_tx, in_rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        #[allow(clippy::result_large_err)]
        let callback =
            |_req: &ServerReq, mut resp: ServerResp| -> Result<ServerResp, ErrorResponse> {
                resp.headers_mut().insert(
                    "Sec-WebSocket-Protocol",
                    HeaderValue::from_static(WS_SUBPROTOCOL),
                );
                Ok(resp)
            };
        let Ok(ws) = accept_hdr_async(stream, callback).await else {
            return;
        };
        let (mut sink, mut rx) = ws.split();
        if let Some(Ok(Message::Text(text))) = rx.next().await
            && let Ok(env) = serde_json::from_str::<Envelope>(text.as_str())
        {
            let _ = in_tx.send(env);
        }
        let welcome = Envelope::new(
            None,
            unix_now(),
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: PROTOCOL_VERSION,
                agent_id: "agent-g3-ws".into(),
                heartbeat_secs: 30,
                idle_timeout_secs: 60,
                catalog_hash: String::new(),
                min_recommended_agent_version: None,
                latest_agent_version: None,
                features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
            }),
        );
        let _ = sink
            .send(Message::Text(
                serde_json::to_string(&welcome).unwrap().into(),
            ))
            .await;
        while let Some(Ok(msg)) = rx.next().await {
            if let Message::Text(text) = msg
                && let Ok(env) = serde_json::from_str::<Envelope>(text.as_str())
            {
                let _ = in_tx.send(env);
            }
        }
    });

    (addr, in_rx)
}

async fn recv_matching<F>(rx: &mut mpsc::UnboundedReceiver<Envelope>, mut pred: F) -> Envelope
where
    F: FnMut(&Envelope) -> bool,
{
    timeout(Duration::from_secs(5), async {
        while let Some(env) = rx.recv().await {
            if pred(&env) {
                return env;
            }
        }
        panic!("ws server channel closed before matching envelope");
    })
    .await
    .expect("timed out waiting for expected WS envelope")
}

#[tokio::test]
async fn g3_ws_session_propagates_runtime_wired_to_wireless_to_wired_transitions() {
    let (addr, mut server_rx) = start_mock_ws_server().await;
    let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock.add_ap(MockWifiAp::brother_vc500w(1, "5555"));

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig {
            scan_interval: Duration::from_secs(60),
            ..Default::default()
        },
    );
    mgr.set_wifi_uplink_hint(hint);

    let cfg = ClientConfig {
        server_url: format!("http://{addr}"),
        ws_path: None,
        agent_id: "agent-g3-ws".into(),
        agent_token: "synth-g3-token".into(),
        ca_cert_path: None,
        allow_insecure_lan: true,
        hostname: "g3-host".into(),
        handshake_timeout: Duration::from_secs(5),
        payload_timeout: Duration::from_secs(5),
        backoff_base: Duration::from_millis(40),
        backoff_cap: Duration::from_millis(100),
        heartbeat_override: Some(Duration::from_secs(30)),
        idle_timeout_override: Some(Duration::from_secs(60)),
        uninstall_drain_timeout: Duration::from_secs(5),
        bt_poll_interval: Duration::from_secs(30),
        wifi_uplink_check_interval: Duration::from_millis(40),
    };
    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (stop_tx, stop_rx) = watch::channel(false);
    let task = tokio::spawn(async move { client.run(stop_rx).await });

    // 1. Initial wired state: Ready + discovered AP attached.
    let _ = recv_matching(&mut server_rx, |env| {
        matches!(
            &env.payload,
            MessageBody::AgentCapabilities(c)
                if c.wifi_direct_status == Some(WifiDirectHostStatus::Ready)
        )
    })
    .await;
    let _ = recv_matching(&mut server_rx, |env| {
        matches!(
            &env.payload,
            MessageBody::AgentDeviceEvent(ev)
                if ev.transport == TransportKind::WifiDirect
                    && ev.kind == DeviceEventKind::Attached
        )
    })
    .await;

    // 2. Switch to pure wireless at runtime -> emits WirelessUplinkDisabled & clears scan device.
    mock.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let _ = recv_matching(&mut server_rx, |env| {
        matches!(
            &env.payload,
            MessageBody::AgentCapabilities(c)
                if c.wifi_direct_status == Some(WifiDirectHostStatus::WirelessUplinkDisabled)
                    && c.transport(TransportKind::WifiDirect).is_none()
        )
    })
    .await;
    let _ = recv_matching(&mut server_rx, |env| {
        matches!(
            &env.payload,
            MessageBody::AgentDeviceEvent(ev)
                if ev.transport == TransportKind::WifiDirect
                    && ev.kind == DeviceEventKind::Detached
        )
    })
    .await;

    // 3. Switch back to wired -> emits Ready & immediately rescans to re-attach the printer.
    mock.set_primary_uplink(PrimaryUplinkKind::Wired);
    let _ = recv_matching(&mut server_rx, |env| {
        matches!(
            &env.payload,
            MessageBody::AgentCapabilities(c)
                if c.wifi_direct_status == Some(WifiDirectHostStatus::Ready)
                    && c.transport(TransportKind::WifiDirect).is_some()
        )
    })
    .await;
    let _ = recv_matching(&mut server_rx, |env| {
        matches!(
            &env.payload,
            MessageBody::AgentDeviceEvent(ev)
                if ev.transport == TransportKind::WifiDirect
                    && ev.kind == DeviceEventKind::Attached
        )
    })
    .await;

    let _ = stop_tx.send(true);
    let _ = task.await;
}
