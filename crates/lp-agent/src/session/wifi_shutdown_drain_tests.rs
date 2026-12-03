//! Repro & regression tests for Blocking #8 (Wi-Fi uplink monitor shutdown drain):
//!
//! The independent [`crate::wifi::monitor::WifiUplinkMonitor`] MUST remain alive until all
//! in-flight writes have drained and `shutdown_wifi()` finishes:
//! 1. While the host stays on wired Ethernet during shutdown drain, the monitor keeps refreshing
//!    the permit so draining print jobs do NOT fail due to permit TTL expiry.
//! 2. If the host switches to pure wireless DURING shutdown drain, the still-running monitor
//!    revokes the permit immediately, aborts the draining Wi-Fi print, and cleans only managed
//!    secondary adapters without touching the newly wireless primary uplink.

use super::{
    mocks::{
        MockBrotherConfig, MockBrotherServer, assert_primary_uplink_untouched, build_wifi_manager,
        sha256_hex,
    },
    ws_tests::{make_ws_client_config, recv_matching, spawn_ws_test_server},
};
use crate::{
    client::{ClientStopReason, PlatformClient},
    state::unix_now,
    wifi::{
        PrimaryUplinkKind,
        mock::{MockWifiAp, MockWifiDirectBackend, MockWifiNic},
    },
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherWifiDirectPlan, ByteRange, Envelope, JobDispatch, JobOutcome,
    MessageBody, TransportKind, TransportPlan, WifiDirectHostStatus, WifiScanRequest,
};
use std::{net::Ipv4Addr, sync::Arc, time::Duration};
use tokio::{
    sync::{Notify, watch},
    time::timeout,
};

struct DrainPrintFixture {
    mock_wifi: MockWifiDirectBackend,
    mgr: crate::session::DeviceManager,
    _srv_pt: MockBrotherServer,
    gate: Arc<Notify>,
    shutdown_tx: watch::Sender<bool>,
    client_task: tokio::task::JoinHandle<anyhow::Result<ClientStopReason>>,
    _sess: super::ws_tests::ConnectedWsSession,
}

async fn start_drain_print_fixture(
    job_id: &str,
    payload_path: &str,
    serial: &str,
) -> DrainPrintFixture {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let gate = Arc::new(Notify::new());
    let srv_pt = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: serial.into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: Some(gate.clone()),
        parallel_barrier: None,
    })
    .await;
    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "70707").with_loopback_endpoints(
            Some(srv_pt.tcp_port),
            None,
            Some(srv_pt.snmp_port),
        ),
    );

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.set_wifi_feature_active(false);

    let mut ws_srv = spawn_ws_test_server(true, mgr.catalog().current_hash()).await;
    let payload = b"WS-SHUTDOWN-DRAIN-PAGE\x1a".to_vec();
    ws_srv
        .payloads
        .lock()
        .unwrap()
        .insert(payload_path.into(), payload.clone());

    let mut cfg = make_ws_client_config(ws_srv.addr);
    // 40 ms check interval -> 120 ms permit evidence TTL.
    cfg.wifi_uplink_check_interval = Duration::from_millis(40);
    cfg.uninstall_drain_timeout = Duration::from_secs(5);
    let client = PlatformClient::new(cfg, mgr.clone()).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    let mut sess = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
        .await
        .unwrap()
        .unwrap();

    // Scan to obtain device_key.
    sess.outbound_tx
        .send(Some(Envelope::new(
            Some("req-scan".into()),
            unix_now(),
            MessageBody::WifiScan(WifiScanRequest {
                include_unrecognized: true,
            }),
        )))
        .unwrap();
    let scan_reply = recv_matching(&mut sess.inbound_rx, |e| {
        e.req_id.as_deref() == Some("req-scan")
    })
    .await;
    let device_key = match scan_reply.payload {
        MessageBody::WifiScanResult(r) => {
            assert!(r.ok && !r.devices.is_empty(), "scan must find AP: {r:?}");
            r.devices[0].device_key.clone()
        }
        other => panic!("unexpected reply: {other:?}"),
    };

    // Dispatch print job paused at `gate` after bytes arrive at printer.
    let dispatch = JobDispatch {
        job_id: job_id.into(),
        device_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: payload_path.into(),
        payload_ticket: "ticket-drain".into(),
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
            invalidate_bytes: 0,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 300,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };
    sess.outbound_tx
        .send(Some(Envelope::new(
            Some("req-job".into()),
            unix_now(),
            MessageBody::JobDispatch(dispatch),
        )))
        .unwrap();

    timeout(Duration::from_secs(4), srv_pt.writing_started.notified())
        .await
        .expect("printer must begin receiving print job");
    assert!(
        mgr.active_write_count() >= 1,
        "print job must be an active in-flight write before shutdown"
    );

    DrainPrintFixture {
        mock_wifi,
        mgr,
        _srv_pt: srv_pt,
        gate,
        shutdown_tx,
        client_task,
        _sess: sess,
    }
}

#[tokio::test]
async fn r3b_repro_b8_shutdown_drain_keeps_uplink_monitor_alive_while_wired_stays_healthy() {
    let fx = start_drain_print_fixture(
        "job-r3b-b8-drain-wired",
        "/api/agent/jobs/r3b-b8-wired/payload",
        "SYNTH-B8-WIRED",
    )
    .await;

    let inspects_before_shutdown = fx.mock_wifi.inspect_count();
    let _ = fx.shutdown_tx.send(true);

    // Stay in shutdown drain for 360 ms (> 3x the 120 ms permit TTL) while wired stays healthy.
    tokio::time::sleep(Duration::from_millis(360)).await;
    let inspects_during_drain = fx.mock_wifi.inspect_count();
    assert!(
        inspects_during_drain >= inspects_before_shutdown + 3,
        "uplink monitor MUST keep running periodic inspections during shutdown drain (before={inspects_before_shutdown}, during={inspects_during_drain})"
    );

    fx.gate.notify_one();
    let stop = timeout(Duration::from_secs(5), fx.client_task)
        .await
        .expect("client must exit after drain")
        .unwrap()
        .unwrap();
    assert_eq!(stop, ClientStopReason::Shutdown);

    let outcome = fx
        .mgr
        .recent_job_outcomes()
        .into_iter()
        .find(|o| o.job_id == "job-r3b-b8-drain-wired")
        .expect("draining job outcome must be recorded");
    assert_eq!(
        outcome.outcome,
        JobOutcome::Completed,
        "draining job MUST complete when wired uplink stays healthy, not fail on TTL expiry: {outcome:?}"
    );
    assert!(fx.mock_wifi.all_nics_clean());
    assert_primary_uplink_untouched(&fx.mock_wifi);
}

#[tokio::test]
async fn r3b_b8_shutdown_drain_still_revokes_if_uplink_flips_to_wireless() {
    let fx = start_drain_print_fixture(
        "job-r3b-b8-drain-wireless",
        "/api/agent/jobs/r3b-b8-wireless/payload",
        "SYNTH-B8-WIFI",
    )
    .await;

    let _ = fx.shutdown_tx.send(true);
    tokio::time::sleep(Duration::from_millis(60)).await;

    // Flip host uplink to pure wireless during shutdown drain.
    fx.mock_wifi.add_nic(MockWifiNic::primary_wifi_uplink(
        9,
        "OfficeMainWiFi",
        Ipv4Addr::new(203, 0, 113, 10),
    ));
    fx.mock_wifi.set_primary_uplink(PrimaryUplinkKind::Wireless);

    // Client must revoke the permit, abort the draining Wi-Fi job, and exit WITHOUT waiting
    // for `gate` or `print_timeout_ms`.
    let stop = timeout(Duration::from_secs(3), fx.client_task)
        .await
        .expect("wireless switch during drain must revoke and finish promptly")
        .unwrap()
        .unwrap();
    fx.gate.notify_one();
    assert_eq!(stop, ClientStopReason::Shutdown);

    let outcome = fx
        .mgr
        .recent_job_outcomes()
        .into_iter()
        .find(|o| o.job_id == "job-r3b-b8-drain-wireless")
        .expect("revoked draining job outcome must be recorded");
    assert_ne!(
        outcome.outcome,
        JobOutcome::Completed,
        "draining job MUST NOT complete after host switches to wireless: {outcome:?}"
    );
    assert_eq!(
        fx.mgr.wifi_pool().permit_snapshot().host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled,
        "uplink monitor must actively observe wireless switch during drain (not merely expire on TTL)"
    );
    assert!(fx.mock_wifi.all_nics_clean());
    assert_primary_uplink_untouched(&fx.mock_wifi);
}
