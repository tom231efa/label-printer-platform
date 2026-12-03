//! Regression integration tests for Wi-Fi Direct host-status error hints (`UserWifiBusy` ->
//! "无线网卡已被占用", `NoDedicatedNic` -> "直连需独立无线网卡", `LocationPermissionDenied` ->
//! "需开启系统位置权限") across probe, print, tape feed, device settings, and QL2 cancel paths.

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/wifi_direct_helpers.rs"]
mod wd;

use harness::{AgentTestServer, ok_probe_result, recv_env, send_env, wait_until};
use label_printer_platform::{
    models,
    protocol::{brother_tdrj, epson},
};
use lp_agent_proto::{
    AgentInventory, DeviceCancelResult, DeviceProbeResult, DeviceSettingsResult,
    DeviceTapeFeedResult, ErrorCode, IdentificationConfidence, JobOutcome, JobResult, MessageBody,
    PROTOCOL_FEATURE_WIFI_DIRECT, ProtocolErrorFrame, RawStatusFormat, TransportKind,
    WifiCredentialState, WifiDirectHostStatus,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use wd::{
    handshake_wifi, probe_wifi_via_api, submit_native_auto_size, usb_reported, wd_device, wifi_caps,
};

fn rj4255_ready_frame() -> [u8; brother_tdrj::STATUS_FRAME_LEN] {
    let spec = brother_tdrj::find_model("RJ-4255WB").unwrap();
    let mut raw = [0_u8; brother_tdrj::STATUS_FRAME_LEN];
    raw[0..6].copy_from_slice(&[0x80, 0x20, 0x42, spec.series_code, spec.model_code, 0x30]);
    raw[10] = 58;
    raw[11] = 0x4A;
    raw[14] = 0x3F;
    raw[15] = spec.capabilities.expected_mode_byte.unwrap_or(0x00);
    raw
}

fn send_host_status(
    ws: &mut harness::WsClient,
    status: WifiDirectHostStatus,
) -> impl std::future::Future<Output = ()> + '_ {
    let caps = wifi_caps(status, &["wifi:wlan1"]);
    send_env(ws, None, MessageBody::AgentCapabilities(caps))
}

#[tokio::test]
async fn wifi_direct_user_wifi_busy_hint_matches_across_probe_print_feed_settings_and_cancel() {
    let srv = AgentTestServer::start(true).await;
    let (_, pair_code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&pair_code, "wd-hint-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wd-hint-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let z5000_key = "wifi-020000007001";
    let rj_key = "wifi-020000007002";
    let ql2_key = "wifi-020000007003";
    let usb_key = "04f9-2083-sn-USBHINT1";
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                wd_device(
                    z5000_key,
                    models::ADAPTER_EPSON_LABELWORKS,
                    "Epson",
                    "LW-Z5000",
                    Some("Z5000-HINT-1"),
                    "DIRECT-7001_LW-Z5000",
                    "02:00:00:00:70:01",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    false,
                    Some("wifi:wlan1"),
                ),
                wd_device(
                    rj_key,
                    models::ADAPTER_BROTHER_TDRJ,
                    "Brother",
                    "RJ-4255WB",
                    Some("RJ-HINT-1"),
                    "DIRECT-7002_RJ-4255WB",
                    "02:00:00:00:70:02",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    false,
                    Some("wifi:wlan1"),
                ),
                wd_device(
                    ql2_key,
                    models::ADAPTER_BROTHER_QL2,
                    "Brother",
                    "QL-2150NWB",
                    Some("QL2-HINT-1"),
                    "DIRECT-7003_QL-2150NWB",
                    "02:00:00:00:70:03",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    false,
                    Some("wifi:wlan1"),
                ),
                usb_reported(
                    usb_key,
                    0x04F9,
                    0x2083,
                    models::ADAPTER_BROTHER_RASTER,
                    "Brother",
                    "PT-E850TKW",
                    "USBHINT1",
                ),
            ],
        }),
    )
    .await;

    // Answer the automatic USB probe triggered on auto-registration.
    let auto_env = recv_env(&mut ws).await;
    if let MessageBody::DeviceProbe(req) = auto_env.payload {
        let mut pt_raw = [0u8; 32];
        pt_raw[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x6D, 0x30]);
        pt_raw[10] = 24;
        pt_raw[11] = 0x01;
        send_env(
            &mut ws,
            auto_env.req_id,
            ok_probe_result(
                req.device_key,
                &pt_raw,
                RawStatusFormat::Brother32b,
                "PT-E850TKW",
                Some((0x30, 0x6D)),
            ),
        )
        .await;
    }

    wait_until(|| async { srv.state.store.printers().unwrap().len() == 4 }).await;
    let printers = srv.state.store.printers().unwrap();
    let z5000 = printers
        .iter()
        .find(|p| p.config.model == "LW-Z5000")
        .unwrap()
        .clone();
    let rj = printers
        .iter()
        .find(|p| p.config.model == "RJ-4255WB")
        .unwrap()
        .clone();
    let ql2 = printers
        .iter()
        .find(|p| p.config.model == "QL-2150NWB")
        .unwrap()
        .clone();
    let usb_pt = printers
        .iter()
        .find(|p| p.config.model == "PT-E850TKW")
        .unwrap()
        .clone();

    // Seed RJ-4255WB with a ready probe observation so native print jobs can be dispatched.
    let spec = brother_tdrj::find_model("RJ-4255WB").unwrap();
    let rj_raw = rj4255_ready_frame();
    let (sc, _) = probe_wifi_via_api(
        &srv,
        &mut ws,
        &rj.id,
        &rj_raw,
        RawStatusFormat::Brother32b,
        "RJ-4255WB",
        Some((spec.series_code, spec.model_code)),
    )
    .await;
    assert_eq!(sc, StatusCode::OK);

    // Exercise every path under BOTH UserWifiBusy ("无线网卡已被占用") and NoDedicatedNic
    // ("直连需独立无线网卡"), plus LocationPermissionDenied ("需开启系统位置权限") vs
    // PermissionDenied ("代理缺少网络权限").
    for (host_status, err_code, expected_text) in [
        (
            WifiDirectHostStatus::UserWifiBusy,
            ErrorCode::WifiNoDedicatedNic,
            "无线网卡已被占用",
        ),
        (
            WifiDirectHostStatus::NoDedicatedNic,
            ErrorCode::WifiNoDedicatedNic,
            "直连需独立无线网卡",
        ),
        (
            WifiDirectHostStatus::LocationPermissionDenied,
            ErrorCode::WifiPermissionDenied,
            "需开启系统位置权限",
        ),
        (
            WifiDirectHostStatus::PermissionDenied,
            ErrorCode::WifiPermissionDenied,
            "代理缺少网络权限",
        ),
    ] {
        send_host_status(&mut ws, host_status).await;
        wait_until(|| async {
            srv.state.agents.wifi_direct_status(&enrolled.agent_id) == Some(host_status)
        })
        .await;

        // 1a. Probe (!res.ok)
        let probe_fut = srv.admin(
            Method::POST,
            format!("/api/printers/{}/probe", z5000.id),
            None,
        );
        let ws_fut = async {
            let env = recv_env(&mut ws).await;
            let MessageBody::DeviceProbe(req) = env.payload else {
                panic!("expected DeviceProbe, got {:?}", env.payload);
            };
            send_env(
                &mut ws,
                env.req_id,
                MessageBody::DeviceProbeResult(DeviceProbeResult {
                    device_key: req.device_key,
                    ok: false,
                    raw_status_b64: None,
                    status_format: None,
                    raw_media_chip_b64: None,
                    model_hint: None,
                    series_code: None,
                    model_code: None,
                    editor_lite: false,
                    error_code: Some(err_code),
                    error_message: Some("raw agent message".into()),
                    observed_at: 0,
                }),
            )
            .await;
        };
        let ((probe_sc, probe_body), ()) = tokio::join!(probe_fut, ws_fut);
        assert_eq!(
            probe_sc,
            StatusCode::OK,
            "probe ({host_status:?}): {probe_body}"
        );
        assert_eq!(probe_body["status"], "offline");
        assert_eq!(
            probe_body["last_error"], expected_text,
            "probe !ok under {host_status:?}: {probe_body}"
        );

        // 1b. Probe (MessageBody::Error)
        let probe_err_fut = srv.admin(
            Method::POST,
            format!("/api/printers/{}/probe", z5000.id),
            None,
        );
        let ws_err_fut = async {
            let env = recv_env(&mut ws).await;
            assert!(matches!(env.payload, MessageBody::DeviceProbe(_)));
            send_env(
                &mut ws,
                env.req_id,
                MessageBody::Error(ProtocolErrorFrame {
                    code: err_code,
                    message: "raw proto error".into(),
                    retryable: false,
                }),
            )
            .await;
        };
        let ((pe_sc, pe_body), ()) = tokio::join!(probe_err_fut, ws_err_fut);
        assert_eq!(
            pe_sc,
            StatusCode::OK,
            "probe err ({host_status:?}): {pe_body}"
        );
        assert_eq!(
            pe_body["last_error"], expected_text,
            "probe Error under {host_status:?}: {pe_body}"
        );

        // 2. Tape feed (!res.ok)
        let feed_fut = srv.admin(
            Method::POST,
            format!("/api/printers/{}/tape-feed", z5000.id),
            Some(json!({ "cut": false })),
        );
        let ws_feed_fut = async {
            let env = recv_env(&mut ws).await;
            let MessageBody::DeviceTapeFeed(req) = env.payload else {
                panic!("expected DeviceTapeFeed, got {:?}", env.payload);
            };
            send_env(
                &mut ws,
                env.req_id,
                MessageBody::DeviceTapeFeedResult(DeviceTapeFeedResult {
                    device_key: req.device_key,
                    ok: false,
                    error_code: Some(err_code),
                    error_message: Some("raw feed error".into()),
                    final_raw_status_b64: None,
                }),
            )
            .await;
        };
        let ((feed_sc, feed_body), ()) = tokio::join!(feed_fut, ws_feed_fut);
        assert_eq!(feed_sc, StatusCode::CONFLICT, "{feed_body}");
        assert_eq!(
            feed_body["error"], expected_text,
            "tape feed under {host_status:?}: {feed_body}"
        );

        // 3a. Device settings read (!res.ok)
        let read_fut = srv.admin(
            Method::POST,
            format!("/api/printers/{}/device-settings/read", z5000.id),
            None,
        );
        let ws_read_fut = async {
            let env = recv_env(&mut ws).await;
            let MessageBody::DeviceSettings(req) = env.payload else {
                panic!("expected DeviceSettings read, got {:?}", env.payload);
            };
            send_env(
                &mut ws,
                env.req_id,
                MessageBody::DeviceSettingsResult(DeviceSettingsResult {
                    device_key: req.device_key,
                    ok: false,
                    values: vec![],
                    writes: vec![],
                    error_code: Some(err_code),
                    error_message: Some("raw settings read error".into()),
                    final_raw_status_b64: None,
                }),
            )
            .await;
        };
        let ((read_sc, read_body), ()) = tokio::join!(read_fut, ws_read_fut);
        assert_eq!(read_sc, StatusCode::CONFLICT, "{read_body}");
        assert_eq!(
            read_body["error"], expected_text,
            "settings read under {host_status:?}: {read_body}"
        );

        // 3b. Device settings write (!res.ok)
        let write_fut = srv.admin(
            Method::PUT,
            format!("/api/printers/{}/device-settings", z5000.id),
            Some(json!({ "half_cut_depth": 1, "confirm_unverified_model": true })),
        );
        let ws_write_fut = async {
            let env = recv_env(&mut ws).await;
            let MessageBody::DeviceSettings(req) = env.payload else {
                panic!("expected DeviceSettings write, got {:?}", env.payload);
            };
            send_env(
                &mut ws,
                env.req_id,
                MessageBody::DeviceSettingsResult(DeviceSettingsResult {
                    device_key: req.device_key,
                    ok: false,
                    values: vec![],
                    writes: vec![],
                    error_code: Some(err_code),
                    error_message: Some("raw settings write error".into()),
                    final_raw_status_b64: None,
                }),
            )
            .await;
        };
        let ((write_sc, write_body), ()) = tokio::join!(write_fut, ws_write_fut);
        assert_eq!(write_sc, StatusCode::CONFLICT, "{write_body}");
        assert_eq!(
            write_body["error"], expected_text,
            "settings write under {host_status:?}: {write_body}"
        );

        // 4. QL2 cancel (!res.ok)
        let cancel_fut = srv.admin(
            Method::POST,
            format!("/api/printers/{}/cancel", ql2.id),
            None,
        );
        let ws_cancel_fut = async {
            let env = recv_env(&mut ws).await;
            let MessageBody::DeviceCancel(req) = env.payload else {
                panic!("expected DeviceCancel, got {:?}", env.payload);
            };
            send_env(
                &mut ws,
                env.req_id,
                MessageBody::DeviceCancelResult(DeviceCancelResult {
                    device_key: req.device_key,
                    ok: false,
                    error_code: Some(err_code),
                    error_message: Some("raw cancel error".into()),
                }),
            )
            .await;
        };
        let ((cancel_sc, cancel_body), ()) = tokio::join!(cancel_fut, ws_cancel_fut);
        assert_eq!(cancel_sc, StatusCode::CONFLICT, "{cancel_body}");
        assert_eq!(
            cancel_body["error"], expected_text,
            "QL2 cancel under {host_status:?}: {cancel_body}"
        );

        // 5. Print (PreStartFailed) — answer any preflight probe cleanly, then fail dispatch.
        let job_id = submit_native_auto_size(
            &srv,
            &rj.id,
            None,
            &format!("wd-hint-print-{host_status:?}"),
        )
        .await;
        let dispatch = loop {
            let env = recv_env(&mut ws).await;
            match env.payload {
                MessageBody::DeviceProbe(req) => {
                    send_env(
                        &mut ws,
                        env.req_id,
                        ok_probe_result(
                            req.device_key,
                            &rj_raw,
                            RawStatusFormat::Brother32b,
                            "RJ-4255WB",
                            Some((spec.series_code, spec.model_code)),
                        ),
                    )
                    .await;
                }
                MessageBody::JobDispatch(d) => break d,
                other => panic!("unexpected frame: {other:?}"),
            }
        };
        assert_eq!(dispatch.job_id, job_id);
        send_env(
            &mut ws,
            None,
            MessageBody::JobResult(JobResult {
                job_id: job_id.clone(),
                device_key: dispatch.device_key,
                outcome: JobOutcome::PreStartFailed,
                confirmed_pages: 0,
                transmitted_pages: Some(0),
                total_pages: 1,
                busy: false,
                error_code: Some(err_code),
                message: Some("raw print prestart error".into()),
                final_raw_status_b64: None,
            }),
        )
        .await;
        wait_until(|| async {
            srv.state
                .store
                .job(&job_id)
                .unwrap()
                .is_some_and(|j| j.status == "failed")
        })
        .await;
        let failed_job = srv.state.store.job(&job_id).unwrap().unwrap();
        let expected_detail = format!("发送前校验失败：{expected_text}");
        assert_eq!(
            failed_job.detail.as_deref(),
            Some(expected_detail.as_str()),
            "print PreStartFailed under {host_status:?}: {failed_job:?}"
        );
    }

    // 6. Unrelated error code (DeviceNotFound) under UserWifiBusy must keep "设备未连接",
    //    and a USB printer on the same host returning code=None + custom message must NOT be
    //    overwritten with a Wi-Fi Direct host status hint.
    send_host_status(&mut ws, WifiDirectHostStatus::UserWifiBusy).await;
    wait_until(|| async {
        srv.state.agents.wifi_direct_status(&enrolled.agent_id)
            == Some(WifiDirectHostStatus::UserWifiBusy)
    })
    .await;

    let wd_nf_fut = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", z5000.id),
        None,
    );
    let ws_nf_fut = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe");
        };
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceProbeResult(DeviceProbeResult {
                device_key: req.device_key,
                ok: false,
                raw_status_b64: None,
                status_format: None,
                raw_media_chip_b64: None,
                model_hint: None,
                series_code: None,
                model_code: None,
                editor_lite: false,
                error_code: Some(ErrorCode::DeviceNotFound),
                error_message: None,
                observed_at: 0,
            }),
        )
        .await;
    };
    let ((nf_sc, nf_body), ()) = tokio::join!(wd_nf_fut, ws_nf_fut);
    assert_eq!(nf_sc, StatusCode::OK, "{nf_body}");
    assert_eq!(nf_body["last_error"], "设备未连接");

    let usb_probe_fut = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", usb_pt.id),
        None,
    );
    let ws_usb_fut = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected USB DeviceProbe");
        };
        assert_eq!(req.transport, TransportKind::Usb);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceProbeResult(DeviceProbeResult {
                device_key: req.device_key,
                ok: false,
                raw_status_b64: None,
                status_format: None,
                raw_media_chip_b64: None,
                model_hint: None,
                series_code: None,
                model_code: None,
                editor_lite: false,
                error_code: None,
                error_message: Some("纸带卡纸".into()),
                observed_at: 0,
            }),
        )
        .await;
    };
    let ((usb_sc, usb_body), ()) = tokio::join!(usb_probe_fut, ws_usb_fut);
    assert_eq!(usb_sc, StatusCode::OK, "{usb_body}");
    assert_eq!(usb_body["last_error"], "纸带卡纸");

    // 7. Print (Uncertain) under UserWifiBusy also maps WifiNoDedicatedNic -> "无线网卡已被占用".
    let unc_job_id = submit_native_auto_size(&srv, &rj.id, None, "wd-hint-print-uncertain").await;
    let unc_dispatch = loop {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
                send_env(
                    &mut ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &rj_raw,
                        RawStatusFormat::Brother32b,
                        "RJ-4255WB",
                        Some((spec.series_code, spec.model_code)),
                    ),
                )
                .await;
            }
            MessageBody::JobDispatch(d) => break d,
            other => panic!("unexpected frame: {other:?}"),
        }
    };
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: unc_job_id.clone(),
            device_key: unc_dispatch.device_key,
            outcome: JobOutcome::Uncertain,
            confirmed_pages: 0,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: Some(ErrorCode::WifiNoDedicatedNic),
            message: Some("raw uncertain".into()),
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .job(&unc_job_id)
            .unwrap()
            .is_some_and(|j| j.status == "needs_review")
    })
    .await;
    let unc_job = srv.state.store.job(&unc_job_id).unwrap().unwrap();
    assert!(
        unc_job
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("无线网卡已被占用")),
        "print Uncertain under UserWifiBusy: {unc_job:?}"
    );

    // 8. Direct call to epson_tape_feed with MessageBody::Error under UserWifiBusy.
    let feed_err_fut =
        label_printer_platform::agent::transport::epson_tape_feed(&srv.state, &z5000, false);
    let ws_feed_err_fut = async {
        let env = recv_env(&mut ws).await;
        assert!(matches!(env.payload, MessageBody::DeviceTapeFeed(_)));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::Error(ProtocolErrorFrame {
                code: ErrorCode::WifiNoDedicatedNic,
                message: "raw busy".into(),
                retryable: false,
            }),
        )
        .await;
    };
    let (feed_res, ()) = tokio::join!(feed_err_fut, ws_feed_err_fut);
    let Err(epson::FeedError::Device(err)) = feed_res else {
        panic!("expected FeedError::Device, got {feed_res:?}");
    };
    assert_eq!(err.to_string(), "无线网卡已被占用");
}
