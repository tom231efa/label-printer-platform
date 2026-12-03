//! Platform-side end-to-end integration tests for Wi-Fi Direct scheduling & polling suppression:
//! - 15 s background monitor skips disconnected Wi-Fi Direct devices (`connected == false`),
//!   throttles sticky connected devices (`connected == true`) to 30 s with `no_connect == true`,
//!   and preserves cached `ready` state on `no_connect` disconnect races.
//! - Manual sync (`POST /api/printers/{id}/probe`) connects on demand (`no_connect == false`).
//! - Single secondary Wi-Fi NIC concurrency cap projects `"agent_busy"` on peer Wi-Fi Direct
//!   printers while USB printers on the same agent print concurrently without blocking.

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/wifi_direct_helpers.rs"]
mod wd;

use harness::{
    AgentTestServer, brother_status_32b, ok_probe_result, recv_dispatch_answering_probes, recv_env,
    send_env, wait_until,
};
use label_printer_platform::{models, worker};
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, DeviceEventKind, DeviceProbeResult, ErrorCode,
    IdentificationConfidence, JobOutcome, JobResult, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT,
    RawStatusFormat, TransportKind, WifiCredentialState, WifiDirectHostStatus,
};
use reqwest::{Method, StatusCode};
use serde_json::Value;
use std::time::Duration;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::timeout,
};
use wd::{
    assert_no_ws_message, handshake_wifi, probe_wifi_via_api, submit_native_auto_size,
    usb_reported, wd_device, wifi_caps,
};

#[tokio::test]
async fn wifi_direct_background_poll_suppression_throttle_and_manual_sync() {
    let srv = AgentTestServer::start(false).await;
    srv.state.polling.pause_clock();

    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "wd-poll-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wd-poll-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let dev_disconnected = wd_device(
        "wifi-020000003001",
        models::ADAPTER_BROTHER_RASTER,
        "Brother",
        "PT-P950NW",
        Some("PTPOLL001"),
        "DIRECT-0001_PT-P950NW",
        "02:00:00:00:30:01",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::Configured,
        false,
        Some("wifi:wlan1"),
    );
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![dev_disconnected.clone()],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
    let printer = srv.state.store.printers().unwrap().pop().unwrap();

    let (stop_tx, stop_rx) = watch::channel(false);
    let (tick_tx, tick_rx) = mpsc::channel(4);
    let mon_state = srv.state.clone();
    let monitor = tokio::spawn(async move {
        worker::monitor_devices_on_ticks(&mon_state, stop_rx, tick_rx).await;
    });
    let step = || {
        let tx = tick_tx.clone();
        async move {
            let (ack_tx, ack_rx) = oneshot::channel();
            tx.send(ack_tx).await.unwrap();
            timeout(Duration::from_secs(10), ack_rx)
                .await
                .expect("monitor tick timed out")
                .unwrap();
        }
    };

    // Phase A: connected == false -> background monitor sends ZERO probes across 65 s virtual time.
    step().await;
    srv.state.polling.advance_clock(Duration::from_secs(10));
    step().await;
    srv.state.polling.advance_clock(Duration::from_secs(20));
    step().await;
    srv.state.polling.advance_clock(Duration::from_secs(35));
    step().await;
    assert_no_ws_message(&mut ws, Duration::from_millis(200)).await;

    // Phase B: manual sync connects on demand (`no_connect == false`) and brings printer to `ready`.
    let raw_pt = brother_status_32b(0x70, 24, 1);
    let (st, _) = probe_wifi_via_api(
        &srv,
        &mut ws,
        &printer.id,
        &raw_pt,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        srv.state
            .store
            .printer(&printer.id)
            .unwrap()
            .unwrap()
            .status,
        "ready"
    );

    // Phase C: mark device sticky-connected (`connected: true`).
    let mut dev_connected = dev_disconnected;
    dev_connected.wifi_direct.as_mut().unwrap().connected = true;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            transport: TransportKind::WifiDirect,
            device_key: "wifi-020000003001".into(),
            device: Some(dev_connected),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .agents
            .is_wifi_direct_connected(&enrolled.agent_id, "wifi-020000003001")
    })
    .await;

    // At +16 s (past normal 15 s interval, under 30 s Wi-Fi Direct throttle) -> 0 probes.
    srv.state.polling.advance_clock(Duration::from_secs(16));
    step().await;
    assert_no_ws_message(&mut ws, Duration::from_millis(200)).await;

    // At +31 s (>= 30 s) -> background poll fires with `no_connect == true`.
    srv.state.polling.advance_clock(Duration::from_secs(15));
    step().await;
    let bg_env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(bg_req) = bg_env.payload else {
        panic!("expected background DeviceProbe, got {:?}", bg_env.payload);
    };
    assert_eq!(bg_req.transport, TransportKind::WifiDirect);
    assert!(
        bg_req.no_connect,
        "background Wi-Fi Direct poll must set no_connect = true"
    );

    // Disconnect race on `no_connect == true` preserves cached `ready` instead of marking offline.
    send_env(
        &mut ws,
        bg_env.req_id,
        MessageBody::DeviceProbeResult(DeviceProbeResult {
            device_key: bg_req.device_key,
            ok: false,
            error_code: Some(ErrorCode::DeviceNotFound),
            error_message: Some("设备未连接".into()),
            raw_status_b64: None,
            raw_media_chip_b64: None,
            status_format: None,
            model_hint: None,
            series_code: None,
            model_code: None,
            editor_lite: false,
            observed_at: label_printer_platform::model::now(),
        }),
    )
    .await;
    wait_until(|| async { !srv.state.polling.snapshot_for(&printer).in_flight }).await;
    assert_eq!(
        srv.state
            .store
            .printer(&printer.id)
            .unwrap()
            .unwrap()
            .status,
        "ready",
        "no_connect disconnect race must preserve cached ready status"
    );

    let _ = stop_tx.send(true);
    let _ = monitor.await;
}

#[tokio::test]
async fn wifi_direct_single_nic_concurrency_agent_busy_and_usb_independence() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "wd-conc-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wd-conc-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let wd_a = wd_device(
        "wifi-020000004001",
        models::ADAPTER_BROTHER_RASTER,
        "Brother",
        "PT-P950NW",
        Some("WDCONC-A"),
        "DIRECT-000A_PT-P950NW",
        "02:00:00:00:40:01",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::Configured,
        false,
        Some("wifi:wlan1"),
    );
    let wd_b = wd_device(
        "wifi-020000004002",
        models::ADAPTER_BROTHER_RASTER,
        "Brother",
        "PT-P950NW",
        Some("WDCONC-B"),
        "DIRECT-000B_PT-P950NW",
        "02:00:00:00:40:02",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::Configured,
        false,
        Some("wifi:wlan1"),
    );
    let usb_u = usb_reported(
        "04f9-2086-sn-USBCONC-U",
        0x04F9,
        0x2086,
        models::ADAPTER_BROTHER_RASTER,
        "Brother",
        "PT-P950NW",
        "USBCONC-U",
    );

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![wd_a, wd_b, usb_u],
        }),
    )
    .await;

    let raw_pt = brother_status_32b(0x70, 24, 1);
    let usb_probe = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(u_req) = usb_probe.payload else {
        panic!("expected USB probe, got {:?}", usb_probe.payload);
    };
    assert_eq!(u_req.transport, TransportKind::Usb);
    send_env(
        &mut ws,
        usb_probe.req_id,
        ok_probe_result(
            u_req.device_key,
            &raw_pt,
            RawStatusFormat::Brother32b,
            "PT-P950NW",
            Some((0x30, 0x70)),
        ),
    )
    .await;

    wait_until(|| async { srv.state.store.printers().unwrap().len() == 3 }).await;
    let printers = srv.state.store.printers().unwrap();
    let p_a = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with("wifi-020000004001"))
        .unwrap()
        .clone();
    let p_b = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with("wifi-020000004002"))
        .unwrap()
        .clone();
    let p_u = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with("USBCONC-U"))
        .unwrap()
        .clone();

    for p in [&p_a, &p_b] {
        let (st, _) = probe_wifi_via_api(
            &srv,
            &mut ws,
            &p.id,
            &raw_pt,
            RawStatusFormat::Brother32b,
            "PT-P950NW",
            Some((0x30, 0x70)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }

    // Submit job on Wi-Fi Direct A -> dispatched and held in flight on `wifi:wlan1`.
    let job_a = submit_native_auto_size(&srv, &p_a.id, None, "wd-conc-job-a").await;
    let disp_a = recv_dispatch_answering_probes(
        &mut ws,
        &raw_pt,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(disp_a.job_id, job_a);
    assert_eq!(disp_a.transport, TransportKind::WifiDirect);

    // Peer Wi-Fi Direct B projects `agent_busy`; USB U stays `ready`.
    let (_, printers_view) = srv.admin(Method::GET, "/api/printers", None).await;
    let items = printers_view.as_array().unwrap();
    let status_of =
        |id: &str| -> Value { items.iter().find(|p| p["id"] == id).unwrap()["status"].clone() };
    assert_eq!(status_of(&p_b.id), "agent_busy");
    assert_eq!(status_of(&p_u.id), "ready");

    let (_, agents_view) = srv.admin(Method::GET, "/api/agents", None).await;
    let agent_b = agents_view["items"][0]["printers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == p_b.id)
        .unwrap();
    assert_eq!(agent_b["status"], "agent_busy");

    // B stays queued while USB U dispatches immediately in parallel!
    let job_b = submit_native_auto_size(&srv, &p_b.id, None, "wd-conc-job-b").await;
    let job_u = submit_native_auto_size(&srv, &p_u.id, None, "wd-conc-job-u").await;
    let disp_u = recv_dispatch_answering_probes(
        &mut ws,
        &raw_pt,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(disp_u.job_id, job_u);
    assert_eq!(disp_u.transport, TransportKind::Usb);
    assert_eq!(
        srv.state.store.job(&job_b).unwrap().unwrap().status,
        "queued",
        "job B must remain queued while Wi-Fi Direct NIC slot is busy"
    );

    for (jid, key) in [
        (job_u.clone(), disp_u.device_key),
        (job_a.clone(), disp_a.device_key),
    ] {
        send_env(
            &mut ws,
            None,
            MessageBody::JobResult(JobResult {
                job_id: jid,
                device_key: key,
                outcome: JobOutcome::Completed,
                confirmed_pages: 1,
                transmitted_pages: Some(1),
                total_pages: 1,
                busy: false,
                error_code: None,
                message: None,
                final_raw_status_b64: None,
            }),
        )
        .await;
    }

    // Releasing A's slot dispatches B immediately.
    let disp_b = recv_dispatch_answering_probes(
        &mut ws,
        &raw_pt,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(disp_b.job_id, job_b);
    assert_eq!(disp_b.transport, TransportKind::WifiDirect);
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_b.clone(),
            device_key: disp_b.device_key,
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
    )
    .await;

    wait_until(|| async {
        [&job_a, &job_b, &job_u]
            .iter()
            .all(|id| srv.state.store.job(id).unwrap().unwrap().status == "completed")
    })
    .await;
}
