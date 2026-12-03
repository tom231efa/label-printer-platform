//! Platform-side end-to-end integration tests for Wi-Fi Direct transport plans and maintenance ops:
//! - All 6 `TransportPlan::*WifiDirect` dispatch plans (`BrotherWifiDirect`, `BrotherQlWifiDirect`,
//!   `BrotherQl2WifiDirect`, `BrotherTdRjWifiDirect`, `BrotherVc500wWifiDirect`, `EpsonWifiDirect`)
//! - Epson `tape-feed` / `device-settings` and Brother QL2 `cancel` over `WifiDirect`

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/wifi_direct_helpers.rs"]
mod wd;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, brother_status_32b, epson_status_78b, ok_probe_result, recv_env, send_env,
    wait_until,
};
use label_printer_platform::{
    models, print_profiles,
    protocol::{
        brother_ql,
        brother_ql2::{self, QL2_SERIES_CODE, Ql2MediaChipV1, V1_BINARY_LEN},
        brother_tdrj,
    },
};
use lp_agent_proto::{
    AgentInventory, DEFAULT_WIFI_DIRECT_TCP_PORT, DeviceCancelResult, DeviceProbeResult,
    DeviceSettingsOp, DeviceSettingsResult, DeviceTapeFeedResult, IdentificationConfidence,
    JobOutcome, JobResult, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, RawStatusFormat,
    SettingValue, SettingWriteOutcome, TransportKind, TransportPlan, WifiCredentialState,
    WifiDirectHostStatus,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use wd::{
    download_and_verify_payload, handshake_wifi, submit_native_auto_size, wd_device, wifi_caps,
};

fn ql_status_32b(ql: &brother_ql::QlModel, width_code: u8, media_type: u8) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = ql.series_code;
    f[4] = ql.model_code;
    f[5] = 0x30;
    f[10] = width_code;
    f[11] = media_type;
    f
}

fn ql2_status_32b(model_code: u8, width_code: u8, media_type: u8) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = QL2_SERIES_CODE;
    f[4] = model_code;
    f[5] = 0x30;
    f[10] = width_code;
    f[11] = media_type;
    f
}

fn ql2_chip_dc1_62mm() -> Vec<u8> {
    let mut bin = [0u8; V1_BINARY_LEN];
    bin[0x00..0x02].copy_from_slice(&201_u16.to_le_bytes());
    let name = b"62mm";
    bin[0x02..0x02 + name.len()].copy_from_slice(name);
    bin[0x46..0x48].copy_from_slice(&30_480_u16.to_le_bytes());
    bin[0x49] = 1;
    bin[0x4C..0x4E].copy_from_slice(&720_u16.to_le_bytes());
    bin[0x55..0x58].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    bin[0x66..0x68].copy_from_slice(&12_i16.to_le_bytes());
    bin[0x6C..0x6E].copy_from_slice(&709_i16.to_le_bytes());
    bin[0x8A] = 1;
    bin[0x8B] = 62;
    bin[0x8C] = 0;
    let chip = Ql2MediaChipV1::from_bytes(&bin).unwrap();
    brother_ql2::encode_dc1_response(&chip).unwrap().to_vec()
}

fn tdrj_status_32b(spec: &brother_tdrj::TdRjModel) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = spec.series_code;
    f[4] = spec.model_code;
    f[5] = 0x32;
    f[6] = 0x30;
    f
}

fn vc500w_probe_bytes() -> Vec<u8> {
    let cfg = r#"<?xml version="1.0" encoding="UTF-8"?><config><model_name>Brother VC-500W</model_name><serial_number>VCWD8899</serial_number><fw_version_number>1.12</fw_version_number><crossweb_dpi>313</crossweb_dpi><cassette_type>2</cassette_type><width_inches>2.0</width_inches><mediaModes><mediaMode><mode>vivid</mode><speed>1</speed><lpi>313</lpi></mediaMode></mediaModes></config>"#;
    let st = r#"<?xml version="1.0" encoding="UTF-8"?><status><print_state>IDLE</print_state><print_job_stage>READY FOR PRINT</print_job_stage><print_job_error>NONE</print_job_error><remain>80.0</remain></status>"#;
    let mut out = cfg.as_bytes().to_vec();
    out.push(0x00);
    out.extend_from_slice(st.as_bytes());
    out
}

#[tokio::test]
async fn wifi_direct_all_six_transport_plans_dispatch() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "wd-plans-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wd-plans-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let ql810 = &brother_ql::QL_810W;
    let td2350 = brother_tdrj::find_model("TD-2350D (300 dpi)").unwrap();

    let devices = vec![
        wd_device(
            "wifi-020000005001",
            models::ADAPTER_BROTHER_RASTER,
            "Brother",
            "PT-P950NW",
            Some("SN-PT950"),
            "DIRECT-P950_PT-P950NW",
            "02:00:00:00:50:01",
            IdentificationConfidence::Confirmed,
            WifiCredentialState::Configured,
            false,
            Some("wifi:wlan1"),
        ),
        wd_device(
            "wifi-020000005002",
            models::ADAPTER_BROTHER_QL,
            "Brother",
            "QL-810W",
            Some("SN-QL810"),
            "DIRECT-Q810_QL-810W",
            "02:00:00:00:50:02",
            IdentificationConfidence::Confirmed,
            WifiCredentialState::Configured,
            false,
            Some("wifi:wlan1"),
        ),
        wd_device(
            "wifi-020000005003",
            models::ADAPTER_BROTHER_QL2,
            "Brother",
            "QL-2140NW",
            Some("SN-QL2140"),
            "DIRECT-2140_QL-2140NW",
            "02:00:00:00:50:03",
            IdentificationConfidence::Confirmed,
            WifiCredentialState::Configured,
            false,
            Some("wifi:wlan1"),
        ),
        wd_device(
            "wifi-020000005004",
            models::ADAPTER_BROTHER_TDRJ,
            "Brother",
            "TD-2350D (300 dpi)",
            Some("SN-TD2350"),
            "DIRECT-2350_TD-2350D",
            "02:00:00:00:50:04",
            IdentificationConfidence::Confirmed,
            WifiCredentialState::Configured,
            false,
            Some("wifi:wlan1"),
        ),
        wd_device(
            "wifi-020000005005",
            models::ADAPTER_BROTHER_VC500W,
            "Brother",
            "VC-500W",
            Some("VCWD8899"),
            "Brother VC-500W 8899",
            "02:00:00:00:50:05",
            IdentificationConfidence::Confirmed,
            WifiCredentialState::NotRequired,
            false,
            Some("wifi:wlan1"),
        ),
        wd_device(
            "wifi-020000005006",
            models::ADAPTER_EPSON_LABELWORKS,
            "Epson",
            "LW-Z5000",
            None,
            "DIRECT-Z5000-005006",
            "02:00:00:00:50:06",
            IdentificationConfidence::Confirmed,
            WifiCredentialState::Configured,
            false,
            Some("wifi:wlan1"),
        ),
    ];

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory { devices }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 6 }).await;
    let printers = srv.state.store.printers().unwrap();
    let by_model = |m: &str| {
        printers
            .iter()
            .find(|p| p.config.model == m)
            .unwrap()
            .clone()
    };

    struct PlanCase<'a> {
        model_name: &'a str,
        raw: Vec<u8>,
        chip: Option<Vec<u8>>,
        fmt: RawStatusFormat,
        series_model: Option<(u8, u8)>,
        settings_override: Option<Value>,
    }

    let cases = [
        PlanCase {
            model_name: "PT-P950NW",
            raw: brother_status_32b(0x70, 24, 1),
            chip: None,
            fmt: RawStatusFormat::Brother32b,
            series_model: Some((0x30, 0x70)),
            settings_override: None,
        },
        PlanCase {
            model_name: "QL-810W",
            raw: ql_status_32b(ql810, 62, 0x0A),
            chip: None,
            fmt: RawStatusFormat::Brother32b,
            series_model: Some((ql810.series_code, ql810.model_code)),
            settings_override: Some(
                json!({"mode": "standard", "media_code": "62", "cut_mode": "after_job"}),
            ),
        },
        PlanCase {
            model_name: "QL-2140NW",
            raw: ql2_status_32b(brother_ql2::QL_2140NW.model_code, 62, 0x0A),
            chip: Some(ql2_chip_dc1_62mm()),
            fmt: RawStatusFormat::Brother32b,
            series_model: Some((QL2_SERIES_CODE, brother_ql2::QL_2140NW.model_code)),
            settings_override: None,
        },
        PlanCase {
            model_name: "TD-2350D (300 dpi)",
            raw: tdrj_status_32b(td2350),
            chip: None,
            fmt: RawStatusFormat::Brother32b,
            series_model: Some((td2350.series_code, td2350.model_code)),
            settings_override: None,
        },
        PlanCase {
            model_name: "VC-500W",
            raw: vc500w_probe_bytes(),
            chip: None,
            fmt: RawStatusFormat::BrotherVc500wXml,
            series_model: None,
            settings_override: None,
        },
        PlanCase {
            model_name: "LW-Z5000",
            raw: epson_status_78b(5, 0, 0, 0, 0),
            chip: None,
            fmt: RawStatusFormat::EpsonBinary78b,
            series_model: None,
            settings_override: None,
        },
    ];

    for (
        idx,
        PlanCase {
            model_name,
            raw,
            chip,
            fmt,
            series_model,
            settings_override,
        },
    ) in cases.into_iter().enumerate()
    {
        let p = by_model(model_name);
        let http = srv.admin(Method::POST, format!("/api/printers/{}/probe", p.id), None);
        let ws_probe = async {
            let env = recv_env(&mut ws).await;
            let MessageBody::DeviceProbe(req) = env.payload else {
                panic!(
                    "expected DeviceProbe for {model_name}, got {:?}",
                    env.payload
                );
            };
            assert_eq!(req.transport, TransportKind::WifiDirect);
            send_env(
                &mut ws,
                env.req_id,
                MessageBody::DeviceProbeResult(DeviceProbeResult {
                    device_key: req.device_key,
                    ok: true,
                    error_code: None,
                    error_message: None,
                    raw_status_b64: Some(STANDARD.encode(&raw)),
                    raw_media_chip_b64: chip.as_ref().map(|c| STANDARD.encode(c)),
                    status_format: Some(fmt),
                    model_hint: Some(model_name.into()),
                    series_code: series_model.map(|(s, _)| s),
                    model_code: series_model.map(|(_, m)| m),
                    editor_lite: false,
                    observed_at: label_printer_platform::model::now(),
                }),
            )
            .await;
        };
        let ((st, body), ()) = tokio::join!(http, ws_probe);
        assert_eq!(st, StatusCode::OK, "{model_name}: {body}");
        let refreshed = srv.state.store.printer(&p.id).unwrap().unwrap();
        assert!(
            print_profiles::media_signature(&refreshed)
                .unwrap()
                .is_some(),
            "{model_name} must produce media_signature after Wi-Fi Direct probe"
        );

        let job_id =
            submit_native_auto_size(&srv, &p.id, settings_override, &format!("wd-plan-{idx}"))
                .await;

        let dispatch = loop {
            let env = recv_env(&mut ws).await;
            match env.payload {
                MessageBody::DeviceProbe(req) => {
                    send_env(
                        &mut ws,
                        env.req_id,
                        MessageBody::DeviceProbeResult(DeviceProbeResult {
                            device_key: req.device_key,
                            ok: true,
                            error_code: None,
                            error_message: None,
                            raw_status_b64: Some(STANDARD.encode(&raw)),
                            raw_media_chip_b64: chip.as_ref().map(|c| STANDARD.encode(c)),
                            status_format: Some(fmt),
                            model_hint: Some(model_name.into()),
                            series_code: series_model.map(|(s, _)| s),
                            model_code: series_model.map(|(_, m)| m),
                            editor_lite: false,
                            observed_at: label_printer_platform::model::now(),
                        }),
                    )
                    .await;
                }
                MessageBody::JobDispatch(d) => break d,
                other => panic!("unexpected frame for {model_name}: {other:?}"),
            }
        };
        assert_eq!(dispatch.job_id, job_id);
        assert_eq!(dispatch.transport, TransportKind::WifiDirect);

        match (model_name, &dispatch.transport_plan) {
            ("PT-P950NW", TransportPlan::BrotherWifiDirect(pl)) => {
                assert_eq!(pl.tcp_port, DEFAULT_WIFI_DIRECT_TCP_PORT);
                assert!(pl.prefer_snmp);
                assert_eq!(pl.pages.len(), 1);
            }
            ("QL-810W", TransportPlan::BrotherQlWifiDirect(pl)) => {
                assert_eq!(pl.tcp_port, DEFAULT_WIFI_DIRECT_TCP_PORT);
                assert!(pl.prefer_snmp);
                assert_eq!(pl.pages.len(), 1);
            }
            ("QL-2140NW", TransportPlan::BrotherQl2WifiDirect(pl)) => {
                assert_eq!(pl.tcp_port, DEFAULT_WIFI_DIRECT_TCP_PORT);
                assert_eq!(pl.pages.len(), 1);
            }
            ("TD-2350D (300 dpi)", TransportPlan::BrotherTdRjWifiDirect(pl)) => {
                assert_eq!(pl.tcp_port, DEFAULT_WIFI_DIRECT_TCP_PORT);
                assert_eq!(pl.pages.len(), 1);
                assert!(pl.job_trailer.is_some());
            }
            ("VC-500W", TransportPlan::BrotherVc500wWifiDirect(pl)) => {
                assert_eq!(pl.dispatches.len(), 1);
            }
            ("LW-Z5000", TransportPlan::EpsonWifiDirect(pl)) => {
                assert_eq!(pl.tcp_port, DEFAULT_WIFI_DIRECT_TCP_PORT);
                assert_eq!(pl.udp_port, DEFAULT_WIFI_DIRECT_TCP_PORT);
                assert_eq!(pl.groups.len(), 1);
            }
            other => panic!("unexpected TransportPlan for {model_name}: {other:?}"),
        }

        let payload = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
        assert!(!payload.is_empty());

        send_env(
            &mut ws,
            None,
            MessageBody::JobResult(JobResult {
                job_id: job_id.clone(),
                device_key: dispatch.device_key,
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
            srv.state.store.job(&job_id).unwrap().unwrap().status == "completed"
        })
        .await;
    }
}

#[tokio::test]
async fn wifi_direct_maintenance_ops_epson_and_ql2() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "wd-ops-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wd-ops-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                wd_device(
                    "wifi-020000006001",
                    models::ADAPTER_EPSON_LABELWORKS,
                    "Epson",
                    "LW-Z5000",
                    None,
                    "DIRECT-Z5000-006001",
                    "02:00:00:00:60:01",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    false,
                    Some("wifi:wlan1"),
                ),
                wd_device(
                    "wifi-020000006002",
                    models::ADAPTER_BROTHER_QL2,
                    "Brother",
                    "QL-2140NW",
                    Some("SN-QL2OPS"),
                    "DIRECT-2140_QL-2140NW",
                    "02:00:00:00:60:02",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    false,
                    Some("wifi:wlan1"),
                ),
            ],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 2 }).await;
    let printers = srv.state.store.printers().unwrap();
    let epson = printers
        .iter()
        .find(|p| p.config.model == "LW-Z5000")
        .unwrap()
        .clone();
    let ql2 = printers
        .iter()
        .find(|p| p.config.model == "QL-2140NW")
        .unwrap()
        .clone();

    let raw78 = STANDARD.encode(epson_status_78b(5, 0, 0, 0, 0));

    // 1. Epson tape-feed over Wi-Fi Direct
    let feed_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/tape-feed", epson.id),
        Some(json!({"cut": true})),
    );
    let feed_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceTapeFeed(req) = env.payload else {
            panic!("expected DeviceTapeFeed, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::WifiDirect);
        assert!(req.cut);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceTapeFeedResult(DeviceTapeFeedResult {
                device_key: req.device_key,
                ok: true,
                error_code: None,
                error_message: None,
                final_raw_status_b64: Some(raw78.clone()),
            }),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(feed_http, feed_ws);
    assert_eq!(c, StatusCode::OK, "{body}");

    // 2. Epson device-settings read & write over Wi-Fi Direct
    let read_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/device-settings/read", epson.id),
        None,
    );
    let read_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceSettings(req) = env.payload else {
            panic!("expected DeviceSettings read, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::WifiDirect);
        assert!(matches!(req.op, DeviceSettingsOp::Read { .. }));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceSettingsResult(DeviceSettingsResult {
                device_key: req.device_key,
                ok: true,
                error_code: None,
                error_message: None,
                values: vec![SettingValue {
                    item_id: 0x1011,
                    value: 2,
                }],
                writes: vec![],
                final_raw_status_b64: Some(raw78.clone()),
            }),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(read_http, read_ws);
    assert_eq!(c, StatusCode::OK, "{body}");
    assert_eq!(body["settings"]["half_cut_depth"], 2);

    let write_http = srv.admin(
        Method::PUT,
        format!("/api/printers/{}/device-settings", epson.id),
        Some(json!({"half_cut_depth": 3})),
    );
    let write_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceSettings(req) = env.payload else {
            panic!("expected DeviceSettings write, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::WifiDirect);
        assert!(matches!(req.op, DeviceSettingsOp::Write { .. }));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceSettingsResult(DeviceSettingsResult {
                device_key: req.device_key,
                ok: true,
                error_code: None,
                error_message: None,
                values: vec![],
                writes: vec![SettingWriteOutcome {
                    item_id: 0x1011,
                    previous: Some(2),
                    requested: 3,
                    value: 3,
                }],
                final_raw_status_b64: Some(raw78),
            }),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(write_http, write_ws);
    assert_eq!(c, StatusCode::OK, "{body}");
    assert_eq!(body["settings"]["half_cut_depth"], 3);

    // 3. Brother QL2 cancel over Wi-Fi Direct
    let raw_ql2 = ql2_status_32b(brother_ql2::QL_2140NW.model_code, 62, 0x0A);
    let cancel_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/cancel", ql2.id),
        None,
    );
    let cancel_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceCancel(req) = env.payload else {
            panic!("expected DeviceCancel, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::WifiDirect);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceCancelResult(DeviceCancelResult {
                device_key: req.device_key,
                ok: true,
                error_code: None,
                error_message: None,
            }),
        )
        .await;
        let probe_env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(preq) = probe_env.payload else {
            panic!(
                "expected post-cancel DeviceProbe, got {:?}",
                probe_env.payload
            );
        };
        assert_eq!(preq.transport, TransportKind::WifiDirect);
        send_env(
            &mut ws,
            probe_env.req_id,
            ok_probe_result(
                preq.device_key,
                &raw_ql2,
                RawStatusFormat::Brother32b,
                "QL-2140NW",
                Some((QL2_SERIES_CODE, brother_ql2::QL_2140NW.model_code)),
            ),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(cancel_http, cancel_ws);
    assert_eq!(c, StatusCode::OK, "{body}");
    assert_eq!(body["canceled"], true);
}
