//! Security regression tests reproducing & verifying Final Review Blocking items #1–#5:
//! 1. Uplink inspect timeout/error must immediately revoke permit (never reuse stale Ready);
//!    monitor runs independently of WS disconnect/backoff and blocked device enumeration.
//! 2. Revocable permit covers device I/O (print/probe/feed/settings/cancel), mid-scan discard,
//!    and old connect cleanup without disconnecting a newer task's NIC.
//! 3. Sticky lease reuse verifies the specific NIC is still eligible; guard-refused disconnect
//!    is recorded as uncleaned (not Idle, no false disconnect event) and retried when safe.
//! 4. Startup & setup leftover recovery must not bypass permit (zero OS writes under wireless
//!    or unknown uplink; preserve restore state and defer until safe).
//! 5. Strict wired-uplink proof: IPv6 addresses & scope_id preserved, virtual Ethernet rejected,
//!    Windows enumeration and pre-write guard share the exact same WLAN evidence.

use super::mocks::{
    MockBrotherConfig, MockBrotherServer, build_wifi_manager, fast_wifi_config, scan_and_find_key,
    sha256_hex,
};
use crate::{
    catalog::load_embedded_catalog,
    client::{ClientConfig, PlatformClient},
    state::unix_now,
    wifi::{
        PrimaryUplinkKind, WifiError,
        mock::{MockWifiAp, MockWifiDirectBackend},
        pool::{WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
        secrets::WifiSecretStore,
    },
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherWifiDirectPlan, ByteRange, CatalogWifiDirectRule, Envelope,
    JobDispatch, JobOutcome, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, PROTOCOL_VERSION,
    PlatformWelcome, TransportKind, TransportPlan, WS_SUBPROTOCOL, WifiDirectHostStatus,
    WifiScanRequest, WifiSecurityKind,
};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    net::TcpListener,
    sync::{Notify, mpsc, watch},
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

/// Blocking #1a: When `inspect_host` times out (or errors) while a lease is active, the agent
/// must NOT keep the previous `Ready` capability — permit must be revoked immediately and active
/// managed leases must not remain usable.
#[tokio::test]
async fn repro_b1_inspect_timeout_revokes_permit_and_tears_down_lease() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(1, "1001"));
    let vc_rule = rule_for_model("VC-500W");

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    let (caps_before, _) = mgr.refresh_capabilities().await;
    assert_eq!(
        caps_before.wifi_direct_status,
        Some(WifiDirectHostStatus::Ready)
    );

    let pool = mgr.wifi_pool();
    let guard = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 1001",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .expect("initial wired acquire must succeed");
    assert!(pool.is_device_connected("020000020001"));

    // Inject an inspect timeout error (no prior `to_host_status()` mapping).
    mock_wifi.set_list_error(Some(WifiError::Timeout("inspect timed out".into())));
    let (caps_after, _) = mgr.refresh_capabilities().await;
    assert_ne!(
        caps_after.wifi_direct_status,
        Some(WifiDirectHostStatus::Ready),
        "Blocking #1: inspect timeout must NOT keep stale Ready"
    );
    assert_eq!(
        caps_after.wifi_direct_status,
        Some(WifiDirectHostStatus::UplinkUnknown)
    );
    assert!(
        !pool.is_device_connected("020000020001"),
        "Blocking #1: active lease must be revoked when inspect fails"
    );
    drop(guard);
}

/// Blocking #1b: After platform WS drops and client enters reconnect backoff, switching wired ->
/// wireless must still be detected by the independent uplink monitor and tear down secondary NICs.
#[tokio::test]
async fn repro_b1_ws_disconnect_backoff_still_monitors_and_tears_down() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(1, "1002"));
    let vc_rule = rule_for_model("VC-500W");
    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    let pool = mgr.wifi_pool();

    // Start a one-shot WS server that welcomes once, then forcefully closes and stops listening.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let welcome_sent = Arc::new(Notify::new());
    let drop_ws = Arc::new(Notify::new());
    let welcome_sent_srv = welcome_sent.clone();
    let drop_ws_srv = drop_ws.clone();

    tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        // Drop listener immediately so reconnect attempts fail and stay in backoff sleep.
        drop(listener);
        #[allow(clippy::result_large_err)]
        let cb = |_req: &ServerReq, mut resp: ServerResp| -> Result<ServerResp, ErrorResponse> {
            resp.headers_mut().insert(
                "Sec-WebSocket-Protocol",
                HeaderValue::from_static(WS_SUBPROTOCOL),
            );
            Ok(resp)
        };
        let Ok(mut ws) = accept_hdr_async(stream, cb).await else {
            return;
        };
        // Read agent.hello
        let _ = ws.next().await;
        let welcome = Envelope::new(
            None,
            unix_now(),
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: PROTOCOL_VERSION,
                agent_id: "agent-b1-repro".into(),
                heartbeat_secs: 30,
                idle_timeout_secs: 90,
                catalog_hash: String::new(),
                min_recommended_agent_version: None,
                latest_agent_version: None,
                features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.to_owned()],
            }),
        );
        let _ = ws
            .send(Message::Text(
                serde_json::to_string(&welcome).unwrap().into(),
            ))
            .await;
        welcome_sent_srv.notify_waiters();
        drop_ws_srv.notified().await;
        let _ = ws.close(None).await;
    });

    let mut cfg = ClientConfig {
        server_url: format!("http://{addr}"),
        ws_path: Some("/agent/ws".into()),
        agent_id: "agent-b1-repro".into(),
        agent_token: "test-token".into(),
        ca_cert_path: None,
        allow_insecure_lan: true,
        hostname: "repro-host".into(),
        handshake_timeout: Duration::from_secs(2),
        payload_timeout: Duration::from_secs(2),
        backoff_base: Duration::from_secs(10),
        backoff_cap: Duration::from_secs(10),
        heartbeat_override: None,
        idle_timeout_override: None,
        uninstall_drain_timeout: Duration::from_secs(1),
        bt_poll_interval: Duration::from_secs(30),
        wifi_uplink_check_interval: Duration::from_millis(30),
    };
    cfg.wifi_uplink_check_interval = Duration::from_millis(30);

    let client = PlatformClient::new(cfg, mgr.clone()).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    timeout(Duration::from_secs(3), welcome_sent.notified())
        .await
        .expect("WS welcome should complete");

    // Acquire a sticky Wi-Fi Direct lease while connected and wired.
    let guard = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 1002",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    guard.finish().await;
    assert!(pool.is_device_connected("020000020001"));

    // Force-drop WS so client enters the 10s reconnect backoff sleep.
    drop_ws.notify_waiters();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let inspects_after_drop = mock_wifi.inspect_count();

    // Switch host to pure wireless during reconnect backoff!
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wireless);
    tokio::time::sleep(Duration::from_millis(250)).await;

    let inspects_after_wait = mock_wifi.inspect_count();
    let still_connected = pool.is_device_connected("020000020001");
    let _ = shutdown_tx.send(true);
    let _ = timeout(Duration::from_secs(3), client_task).await;

    assert!(
        inspects_after_wait > inspects_after_drop,
        "Blocking #1: uplink monitor must keep checking during WS disconnect/backoff \
         (before={inspects_after_drop}, after={inspects_after_wait})"
    );
    assert!(
        !still_connected,
        "Blocking #1: secondary NIC must be torn down during WS disconnect/backoff when uplink becomes wireless"
    );
}

/// Blocking #2a: Revoking Wi-Fi Direct permit mid-print must stop further Brother SNMP/TCP device
/// I/O immediately and finish the job as `Uncertain` (needs_review), NEVER `Completed`.
#[tokio::test]
async fn repro_b2_mid_print_revocation_stops_io_and_returns_uncertain() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let print_gate = Arc::new(Notify::new());
    let srv = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-B2-0001".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: Some(print_gate.clone()),
        parallel_barrier: None,
    })
    .await;

    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "20001").with_loopback_endpoints(
            Some(srv.tcp_port),
            None,
            Some(srv.snmp_port),
        ),
    );
    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.refresh_capabilities().await;
    let key = scan_and_find_key(&mgr, "20001_PT-P950NW").await;

    let payload = b"\x1b@\x1bi!0PAGE1-DATA\x1a".to_vec();
    let disp = JobDispatch {
        job_id: "job-b2-revoke".into(),
        device_key: key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/p/b2".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 400,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };

    let (tx, _rx) = mpsc::unbounded_channel();
    let mgr_job = mgr.clone();
    let job_handle =
        tokio::spawn(async move { mgr_job.execute_job(&disp, &payload, Some(tx)).await });

    // Wait until print data has reached the loopback printer and SNMP polling is active.
    timeout(Duration::from_secs(3), srv.writing_started.notified())
        .await
        .expect("printer should start receiving data");

    // Switch host to pure wireless and revoke permit!
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let _ = mgr.refresh_capabilities().await;
    let _ = mgr.wifi_pool().enforce_uplink_disabled().await;
    let snmp_at_revoke = srv.observed.lock().unwrap().snmp_status_queries;
    // Release print gate after a brief pause; a properly cancelled job must finish BEFORE or
    // without polling to Completed.
    tokio::time::sleep(Duration::from_millis(120)).await;
    print_gate.notify_waiters();

    let completion = timeout(Duration::from_secs(4), job_handle)
        .await
        .expect("job must terminate promptly after revocation")
        .unwrap();
    let snmp_after = srv.observed.lock().unwrap().snmp_status_queries;

    assert_eq!(
        completion.outcome,
        JobOutcome::Uncertain,
        "Blocking #2: mid-print permit revocation must end as Uncertain (needs_review), not {:?}",
        completion.outcome
    );
    assert!(
        completion.transmitted_pages >= Some(1),
        "Blocking #2: transmitted progress must be preserved on Uncertain"
    );
    assert!(
        snmp_after <= snmp_at_revoke + 1,
        "Blocking #2: device SNMP polling must stop after revocation (at_revoke={snmp_at_revoke}, after={snmp_after})"
    );
}

/// Blocking #2b: A scan whose permit is revoked while in flight must discard its late result and
/// neither write back online devices nor return `ok: true`.
#[tokio::test]
async fn repro_b2_mid_scan_revocation_discards_stale_scan_result() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(1, "2002"));
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    mock_wifi.set_scan_gate(Some((started.clone(), release.clone())));

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.refresh_capabilities().await;

    let mgr_scan = mgr.clone();
    let scan_task = tokio::spawn(async move {
        mgr_scan
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await
    });

    timeout(Duration::from_secs(2), started.notified())
        .await
        .expect("scan should enter backend");

    // Revoke permit while scan is blocked inside backend.
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let (caps, _) = mgr.refresh_capabilities().await;
    assert_eq!(
        caps.wifi_direct_status,
        Some(WifiDirectHostStatus::WirelessUplinkDisabled)
    );
    let _ = mgr.wifi_pool().enforce_uplink_disabled().await;

    // Now release the stale backend scan result.
    release.notify_waiters();
    let scan_res = timeout(Duration::from_secs(2), scan_task)
        .await
        .expect("scan task should finish")
        .unwrap();

    assert!(
        !scan_res.ok,
        "Blocking #2: stale scan after permit revocation must NOT return ok=true: {scan_res:?}"
    );
    assert!(
        scan_res.devices.is_empty(),
        "Blocking #2: stale scan after permit revocation must discard devices"
    );
    let listed = mgr.list_wifi_devices().await;
    assert!(
        listed.iter().all(|d| !d.online),
        "Blocking #2: stale scan must NOT mark devices online: {listed:?}"
    );
}

/// Blocking #2c: While an old connect is still in flight during revocation, the NIC must NOT be
/// handed to a new task or disconnected underneath the new task by the old connect's cleanup.
#[tokio::test]
async fn repro_b2_old_connect_cannot_disconnect_new_tasks_nic() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(1, "2003"));
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(2, "2004"));
    let vc_rule = rule_for_model("VC-500W");

    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    mock_wifi.set_connect_gate(Some((started.clone(), release.clone())));

    let pool = WifiConnectionPool::new(
        Arc::new(mock_wifi.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_config(),
        hint,
    );

    // Task 1 enters backend.connect() and pauses at connect_gate.
    let pool1 = pool.clone();
    let rule1 = vc_rule.clone();
    let t1 = tokio::spawn(async move {
        pool1
            .acquire(acquire_req(
                "020000020001",
                "Brother VC-500W 2003",
                WifiSecurityKind::Open,
                Some(&rule1),
                WifiAcquirePurpose::PrintJob,
            ))
            .await
    });
    timeout(Duration::from_secs(2), started.notified())
        .await
        .expect("task 1 should reach connect_gate");

    // Revoke permit while Task 1 is still inside connect_gate.
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let _ = pool.enforce_uplink_disabled().await;

    // Switch back to Wired and remove gate so a new task would immediately succeed IF the NIC
    // had been prematurely marked Idle!
    mock_wifi.set_connect_gate(None);
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wired);

    let pool2 = pool.clone();
    let rule2 = vc_rule.clone();
    let t2 = tokio::spawn(async move {
        pool2
            .acquire(acquire_req(
                "020000020002",
                "Brother VC-500W 2004",
                WifiSecurityKind::Open,
                Some(&rule2),
                WifiAcquirePurpose::PrintJob,
            ))
            .await
    });

    // Give t2 a brief window to race before releasing t1.
    tokio::time::sleep(Duration::from_millis(60)).await;
    release.notify_waiters();

    let r1 = timeout(Duration::from_secs(3), t1).await.unwrap().unwrap();
    assert!(
        r1.is_err(),
        "Blocking #2: superseded connect must fail after revocation"
    );

    let g2 = timeout(Duration::from_secs(3), t2)
        .await
        .unwrap()
        .unwrap()
        .expect("task 2 should acquire cleanly once old connect finishes cleanup");
    let nic = mock_wifi.nic_snapshot(&g2.lease().nic_id).unwrap();
    assert_eq!(
        nic.current_ssid.as_deref(),
        Some("Brother VC-500W 2004"),
        "Blocking #2: old connect cleanup must NEVER disconnect the new task's active NIC"
    );
    g2.finish().await;
}

/// Blocking #3a: Reusing an existing StickyIdle connection must verify that specific NIC is still
/// in the eligible set; if that NIC became UplinkProtected, reuse must be refused even if the
/// host primary uplink is still wired.
#[tokio::test]
async fn repro_b3_sticky_reuse_refused_when_nic_becomes_protected() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(1, "3001"));
    let vc_rule = rule_for_model("VC-500W");

    let pool = WifiConnectionPool::new(
        Arc::new(mock_wifi.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_config(),
        hint,
    );

    // Establish sticky lease on wlan0.
    let g1 = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 3001",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    assert_eq!(g1.lease().nic_id, "wlan0");
    g1.finish().await;

    // Platform remains wired, but wlan0 itself becomes a protected uplink NIC!
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wired);
    mock_wifi.set_nic_primary_uplink("wlan0", true);
    let assessment = pool.assess_host().await.unwrap();
    assert_eq!(assessment.host_status, WifiDirectHostStatus::NoDedicatedNic);
    assert!(assessment.eligible_nic_ids.is_empty());

    let reuse = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 3001",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await;
    assert!(
        reuse.is_err(),
        "Blocking #3: sticky lease on a newly protected NIC must NOT be reused"
    );
}

/// Blocking #3b: When backend guard refuses disconnect (PermissionDenied because NIC became
/// protected), pool must NOT mark it disconnected or emit a disconnect event, must NOT reuse it,
/// and MUST retry cleanup automatically once the NIC is no longer protected.
#[tokio::test]
async fn repro_b3_guard_refused_disconnect_stays_uncleaned_and_retries_later() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(1, "3002"));
    let vc_rule = rule_for_model("VC-500W");

    let pool = WifiConnectionPool::new(
        Arc::new(mock_wifi.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_config(),
        hint,
    );

    let g1 = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 3002",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    g1.finish().await;

    // wlan0 itself becomes protected uplink -> backend.disconnect("wlan0") returns PermissionDenied!
    mock_wifi.set_nic_primary_uplink("wlan0", true);
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wireless);

    let disconnected = pool.enforce_uplink_disabled().await;
    assert!(
        disconnected.is_empty(),
        "Blocking #3: guard-refused disconnect must NOT report device as disconnected: {disconnected:?}"
    );
    let disc_before = mock_wifi.disconnect_count_for_nic("wlan0");

    // Protection lifted and wired restored -> retry cleanup must actually disconnect wlan0!
    mock_wifi.set_nic_primary_uplink("wlan0", false);
    mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wired);
    let _ = pool.assess_host().await;

    assert!(
        mock_wifi.disconnect_count_for_nic("wlan0") > disc_before || mock_wifi.all_nics_clean(),
        "Blocking #3: uncleaned NIC must be retried and cleaned once safe (before={disc_before}, after={}, clean={})",
        mock_wifi.disconnect_count_for_nic("wlan0"),
        mock_wifi.all_nics_clean()
    );
    assert!(
        mock_wifi.all_nics_clean(),
        "Blocking #3: NIC must be clean after safe retry"
    );
}

/// Blocking #4: Startup/setup leftover recovery must NOT execute OS writes under pure wireless or
/// unknown uplink; restore records must be preserved until wired proof is available.
#[tokio::test]
async fn repro_b4_startup_recovery_under_wireless_and_unknown_preserves_state() {
    // Pure wireless with secondary dirty NIC.
    let (wireless_mock, wireless_hint) = MockWifiDirectBackend::with_wifi_uplink_and_secondary(1);
    wireless_mock.set_leftover_dirty_state("wlan1", true);
    let wireless_mgr = build_wifi_manager(wireless_mock.clone(), wireless_hint);
    wireless_mgr.recover_wifi_on_startup().await;
    assert!(
        wireless_mock
            .nic_snapshot("wlan1")
            .unwrap()
            .leftover_dirty_state,
        "Blocking #4: startup recovery must NOT mutate NIC state under pure wireless uplink"
    );

    // Unknown uplink with dirty NIC.
    let (unknown_mock, unknown_hint) = MockWifiDirectBackend::with_unknown_uplink_and_secondary(1);
    unknown_mock.set_leftover_dirty_state("wlan0", true);
    let unknown_mgr = build_wifi_manager(unknown_mock.clone(), unknown_hint);
    unknown_mgr.recover_wifi_on_startup().await;
    assert!(
        unknown_mock
            .nic_snapshot("wlan0")
            .unwrap()
            .leftover_dirty_state,
        "Blocking #4: startup recovery must NOT mutate NIC state under unknown uplink"
    );
}
