//! Platform-side end-to-end integration tests for Commit 4 transport parity:
//! - Classic Bluetooth (SPP / RFCOMM) for `brother_ql`, `brother_ql2` (including `device.cancel`),
//!   `brother_tdrj`, and `brother_fbpl`.
//! - 167-model hardware-vs-platform transport parity invariant (network, USB + PID, Classic BT).
//! - PT-9800PCN (`pt-G-9800`) USB local-agent probe, HG tape capabilities, and wire-exact print.

#[path = "common/agent_harness.rs"]
mod harness;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use label_printer_platform::{
    model::Printer,
    models, print_profiles,
    protocol::brother_ql2::{self, QL2_SERIES_CODE, Ql2MediaChipV1, V1_BINARY_LEN},
};
use lp_agent_proto::{
    AgentHello, AgentInventory, DeviceCancelResult, DeviceProbeResult, IdentificationConfidence,
    JobOutcome, JobResult, MessageBody, RawStatusFormat, ReportedDevice, TransportKind,
    TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn bt_device(key: &str, adapter: &str, model: &str, family: &str) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::BtClassic,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: None,
        port_path: Some(key.into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        adapter_id: None,
        protocol_family: Some(family.into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    }
}

fn brother_32b(series: u8, model: u8, width: u8, media_type: u8, mode_flags: u8) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = series;
    f[4] = model;
    f[5] = 0x30;
    f[10] = width;
    f[11] = media_type;
    f[15] = mode_flags;
    f[25] = 0x01;
    f
}

fn fbpl_8b_ready() -> Vec<u8> {
    vec![0x02, 0x40, 0x40, 0x40, 0x40, 0x03, 0x0D, 0x0A]
}

fn ql2_chip_dc1() -> Vec<u8> {
    let mut bin = [0u8; V1_BINARY_LEN];
    bin[0x00..0x02].copy_from_slice(&258_u16.to_le_bytes());
    let name = b"DK-22205 62mm";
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

async fn submit_native(
    srv: &AgentTestServer,
    printer: &Printer,
    pages: &[String],
    copies: u16,
    settings: Value,
    key: &str,
) -> String {
    let (p_code, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer.id,
                "pages_base64": pages,
                "copies": copies,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(p_code, StatusCode::OK, "{preview}");
    let (c_code, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer.id,
                "name": format!("Parity {key}"),
                "pages_base64": pages,
                "copies": copies,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": format!("parity-{key}-00000001"),
            })),
        )
        .await;
    assert_eq!(c_code, StatusCode::CREATED, "{job}");
    job["job"]["id"].as_str().unwrap().to_owned()
}

async fn handshake_usb_bt(
    srv: &AgentTestServer,
    agent_token: &str,
    hostname: &str,
) -> harness::WsClient {
    let mut ws = srv.connect_ws(agent_token).await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.1.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: hostname.into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            capabilities: None,
            supported_features: vec![],
        }),
    )
    .await;
    let welcome = recv_env(&mut ws).await;
    assert!(matches!(welcome.payload, MessageBody::PlatformWelcome(_)));
    ws
}

#[tokio::test]
async fn bt_classic_ql_ql2_tdrj_and_fbpl_end_to_end_probe_print_and_cancel() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "bt-parity-host").await;
    let mut ws = handshake_usb_bt(&srv, &enrolled.agent_token, "bt-parity-host").await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device(
                    "020000000820",
                    models::ADAPTER_BROTHER_QL,
                    "QL-820NWB",
                    "ql-g",
                ),
                bt_device(
                    "020000002150",
                    models::ADAPTER_BROTHER_QL2,
                    "QL-2150NWB",
                    "ql2-bson",
                ),
                bt_device(
                    "020000004250",
                    models::ADAPTER_BROTHER_TDRJ,
                    "RJ-4250WB",
                    "rj-g",
                ),
                bt_device(
                    "020000002055",
                    models::ADAPTER_BROTHER_FBPL,
                    "RJ-2055WB",
                    "fbpl-series43",
                ),
            ],
        }),
    )
    .await;

    let raw_ql = brother_32b(0x34, 0x41, 62, 0x0A, 0x00);
    let raw_ql2 = brother_32b(QL2_SERIES_CODE, 0x35, 62, 0x4A, 0x01);
    let chip_ql2 = ql2_chip_dc1();
    let mut raw_rj = brother_32b(0x37, 0x44, 0, 0x00, 0x00);
    raw_rj[6] = 0x30;
    let raw_fbpl = fbpl_8b_ready();

    for _ in 0..4 {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::BtClassic);
        let reply = match req.device_key.as_str() {
            "020000000820" => ok_probe_result(
                req.device_key,
                &raw_ql,
                RawStatusFormat::Brother32b,
                "QL-820NWB",
                Some((0x34, 0x41)),
            ),
            "020000002150" => MessageBody::DeviceProbeResult(DeviceProbeResult {
                device_key: req.device_key,
                ok: true,
                error_code: None,
                error_message: None,
                raw_status_b64: Some(STANDARD.encode(&raw_ql2)),
                raw_media_chip_b64: Some(STANDARD.encode(&chip_ql2)),
                status_format: Some(RawStatusFormat::Brother32b),
                model_hint: Some("QL-2150NWB".into()),
                series_code: Some(QL2_SERIES_CODE),
                model_code: Some(0x35),
                editor_lite: false,
                observed_at: label_printer_platform::model::now(),
            }),
            "020000004250" => ok_probe_result(
                req.device_key,
                &raw_rj,
                RawStatusFormat::Brother32b,
                "RJ-4250WB",
                Some((0x37, 0x44)),
            ),
            "020000002055" => ok_probe_result(
                req.device_key,
                &raw_fbpl,
                RawStatusFormat::BrotherFbpl8b,
                "RJ-2055WB",
                None,
            ),
            other => panic!("unexpected key {other}"),
        };
        send_env(&mut ws, env.req_id, reply).await;
    }

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 4 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let find_p = |model: &str| {
        printers
            .iter()
            .find(|p| p.config.model == model)
            .unwrap()
            .clone()
    };
    let p_ql = find_p("QL-820NWB");
    let p_ql2 = find_p("QL-2150NWB");
    let p_rj = find_p("RJ-4250WB");
    let p_fbpl = find_p("RJ-2055WB");

    assert_eq!(p_ql.capabilities["source"], "brother_ql_agent_bt");
    assert_eq!(p_ql2.capabilities["source"], "brother_ql2_agent_bt");
    assert_eq!(p_rj.capabilities["source"], "brother_tdrj_agent_bt");
    assert_eq!(p_fbpl.capabilities["source"], "agent_bt");
    for p in [&p_ql, &p_ql2, &p_rj, &p_fbpl] {
        assert!(
            print_profiles::media_signature(p).unwrap().is_some(),
            "{}",
            p.config.model
        );
    }

    // 1. QL-820NWB BT Classic print -> BrotherQlBtClassic with 1000B chunk size.
    let (_, cap_ql) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p_ql.id),
            None,
        )
        .await;
    let h_ql = cap_ql["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let j_ql = submit_native(
        &srv,
        &p_ql,
        &[test_png_b64(300, h_ql)],
        1,
        cap_ql["default_settings"].clone(),
        "ql-bt",
    )
    .await;
    let d_ql = recv_dispatch_answering_probes(
        &mut ws,
        &raw_ql,
        RawStatusFormat::Brother32b,
        "QL-820NWB",
        Some((0x34, 0x41)),
    )
    .await;
    assert_eq!(d_ql.transport, TransportKind::BtClassic);
    assert!(
        matches!(d_ql.transport_plan, TransportPlan::BrotherQlBtClassic(ref p) if p.chunk_size == 1_000)
    );
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: d_ql.job_id,
            device_key: d_ql.device_key,
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&raw_ql)),
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&j_ql).unwrap().unwrap().status == "completed" })
        .await;

    // 2. QL-2150NWB BT Classic print + cancel RPC over BT Classic.
    let (_, cap_ql2) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p_ql2.id),
            None,
        )
        .await;
    let h_ql2 = cap_ql2["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let j_ql2 = submit_native(
        &srv,
        &p_ql2,
        &[test_png_b64(300, h_ql2)],
        1,
        cap_ql2["default_settings"].clone(),
        "ql2-bt",
    )
    .await;
    let d_ql2 = loop {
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
                        raw_status_b64: Some(STANDARD.encode(&raw_ql2)),
                        raw_media_chip_b64: Some(STANDARD.encode(&chip_ql2)),
                        status_format: Some(RawStatusFormat::Brother32b),
                        model_hint: Some("QL-2150NWB".into()),
                        series_code: Some(QL2_SERIES_CODE),
                        model_code: Some(0x35),
                        editor_lite: false,
                        observed_at: label_printer_platform::model::now(),
                    }),
                )
                .await;
            }
            MessageBody::JobDispatch(d) => break d,
            other => panic!("expected DeviceProbe or JobDispatch for QL2, got {other:?}"),
        }
    };
    assert_eq!(d_ql2.transport, TransportKind::BtClassic);
    assert!(
        matches!(d_ql2.transport_plan, TransportPlan::BrotherQl2BtClassic(ref p) if p.chunk_size == 1_000)
    );
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: d_ql2.job_id,
            device_key: d_ql2.device_key,
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&raw_ql2)),
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&j_ql2).unwrap().unwrap().status == "completed" })
        .await;

    let cancel_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/cancel", p_ql2.id),
        None,
    );
    let cancel_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceCancel(req) = env.payload else {
            panic!("expected DeviceCancel, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::BtClassic);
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
        let post = recv_env(&mut ws).await;
        assert!(matches!(post.payload, MessageBody::DeviceProbe(_)));
        send_env(
            &mut ws,
            post.req_id,
            ok_probe_result(
                "020000002150",
                &raw_ql2,
                RawStatusFormat::Brother32b,
                "QL-2150NWB",
                Some((QL2_SERIES_CODE, 0x35)),
            ),
        )
        .await;
    };
    let ((c_st, c_body), ()) = tokio::join!(cancel_http, cancel_ws);
    assert_eq!(c_st, StatusCode::OK, "{c_body}");
    assert_eq!(c_body["canceled"], true);

    // 3. RJ-4250WB BT Classic print -> BrotherTdRjBtClassic.
    let (_, cap_rj) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p_rj.id),
            None,
        )
        .await;
    let h_rj = cap_rj["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let j_rj = submit_native(
        &srv,
        &p_rj,
        &[test_png_b64(300, h_rj)],
        1,
        cap_rj["default_settings"].clone(),
        "rj-bt",
    )
    .await;
    let d_rj = recv_dispatch_answering_probes(
        &mut ws,
        &raw_rj,
        RawStatusFormat::Brother32b,
        "RJ-4250WB",
        Some((0x37, 0x44)),
    )
    .await;
    assert_eq!(d_rj.transport, TransportKind::BtClassic);
    assert!(
        matches!(d_rj.transport_plan, TransportPlan::BrotherTdRjBtClassic(ref p) if p.chunk_size == 1_000)
    );
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: d_rj.job_id,
            device_key: d_rj.device_key,
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&raw_rj)),
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&j_rj).unwrap().unwrap().status == "completed" })
        .await;

    // 4. RJ-2055WB (FBPL) BT Classic print -> BrotherFbplBtClassic.
    let (_, cap_fbpl) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p_fbpl.id),
            None,
        )
        .await;
    let j_fbpl = submit_native(
        &srv,
        &p_fbpl,
        &[test_png_b64(240, 160)],
        2,
        cap_fbpl["default_settings"].clone(),
        "fbpl-bt",
    )
    .await;
    let d_fbpl = recv_dispatch_answering_probes(
        &mut ws,
        &raw_fbpl,
        RawStatusFormat::BrotherFbpl8b,
        "RJ-2055WB",
        None,
    )
    .await;
    assert_eq!(d_fbpl.transport, TransportKind::BtClassic);
    assert_eq!(d_fbpl.total_pages, 2);
    assert!(
        matches!(d_fbpl.transport_plan, TransportPlan::BrotherFbplBtClassic(ref p) if p.chunk_size == 1_000)
    );
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: d_fbpl.job_id,
            device_key: d_fbpl.device_key,
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 2,
            transmitted_pages: Some(2),
            total_pages: 2,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&raw_fbpl)),
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&j_fbpl).unwrap().unwrap().status == "completed" })
        .await;
}

#[test]
fn every_native_model_matches_hardware_transports_for_net_usb_and_bt_classic() {
    use label_printer_platform::{
        agent::{catalog::build_catalog, is_agent_bt_classic_model, is_agent_usb_model},
        models::{self, Profile},
    };

    let catalog = build_catalog();
    let all_models = models::all();
    assert_eq!(all_models.len(), 167);
    assert_eq!(catalog.models.len(), 167);

    for model in all_models {
        let (conns, optional_lan_cradle) = match &model.profile {
            Profile::Brother(b) => (b.connections, false),
            Profile::Epson(e) => (e.connections, false),
            Profile::BrotherQl(ql) => (ql.connections, false),
            Profile::BrotherQl2(ql2) => (ql2.connections, false),
            Profile::BrotherFbpl(f) => (f.connections, false),
            Profile::BrotherTdRj(t) => (t.connections, t.optional_connections.wired_lan_cradle),
            Profile::BrotherVc500w(vc) => (vc.connections, false),
        };
        let hw_net = conns.lan || conns.wifi || optional_lan_cradle;
        assert_eq!(
            model.has_network(),
            hw_net,
            "network parity mismatch for {}",
            model.name
        );
        if hw_net {
            assert_eq!(model.port, 9100, "network port missing for {}", model.name);
        } else {
            assert_eq!(model.port, 0, "unexpected port for {}", model.name);
        }

        let cat = catalog
            .models
            .iter()
            .find(|c| c.adapter == model.adapter && c.model == model.name)
            .unwrap_or_else(|| panic!("missing catalog entry for {}", model.name));

        assert_eq!(
            is_agent_usb_model(model),
            conns.usb,
            "USB parity mismatch for {}",
            model.name
        );
        assert_eq!(
            cat.usb.is_some(),
            conns.usb,
            "catalog USB parity mismatch for {}",
            model.name
        );
        if let Some(usb) = &cat.usb {
            assert!(
                !usb.pids.is_empty(),
                "missing confirmed USB PID for {}",
                model.name
            );
        }

        assert_eq!(
            is_agent_bt_classic_model(model),
            conns.bluetooth_classic,
            "Classic BT parity mismatch for {}",
            model.name
        );
        assert_eq!(
            cat.bluetooth_classic.is_some(),
            conns.bluetooth_classic,
            "catalog Classic BT parity mismatch for {}",
            model.name
        );
    }
}

#[tokio::test]
async fn pt9800pcn_agent_usb_end_to_end_probe_capabilities_and_hg_high_res_print() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "pt9800-usb-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "pt9800-usb-host")
        .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![ReportedDevice {
                device_key: "04f9-202e-sn-9800".into(),
                transport: TransportKind::Usb,
                online: true,
                vid: Some(0x04F9),
                pid: Some(0x202E),
                ieee1284_mfg: Some("Brother".into()),
                ieee1284_mdl: Some("PT-9800PCN".into()),
                serial: Some("SN-9800".into()),
                port_path: None,
                location_warning: None,
                manufacturer: Some("Brother".into()),
                model: Some("PT-9800PCN".into()),
                adapter: Some(models::ADAPTER_BROTHER_RASTER.into()),
                adapter_id: None,
                protocol_family: Some("pt-G-9800".into()),
                editor_lite: false,
                identification_confidence: IdentificationConfidence::Confirmed,
                wifi_direct: None,
            }],
        }),
    )
    .await;

    // PT-9800PCN 32B status: 0x30 / 0x61, 24 mm HG tape (0x09), color bytes & battery fixed 0x00.
    let mut raw_hg = brother_32b(0x30, 0x61, 24, 0x09, 0x00);
    raw_hg[24] = 0x00;
    raw_hg[25] = 0x00;

    let probe_env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(req) = probe_env.payload else {
        panic!("expected DeviceProbe, got {:?}", probe_env.payload);
    };
    assert_eq!(req.transport, TransportKind::Usb);
    assert_eq!(req.device_key, "04f9-202e-sn-9800");
    send_env(
        &mut ws,
        probe_env.req_id,
        ok_probe_result(
            req.device_key,
            &raw_hg,
            RawStatusFormat::Brother32b,
            "PT-9800PCN",
            Some((0x30, 0x61)),
        ),
    )
    .await;

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 1 && list[0].status == "ready"
    })
    .await;

    let printer = srv.state.store.printers().unwrap().pop().unwrap();
    assert_eq!(printer.config.model, "PT-9800PCN");
    assert_eq!(printer.config.media_width_mm, Some(24));
    assert!(print_profiles::media_signature(&printer).unwrap().is_some());

    let (cap_code, cap) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", printer.id),
            None,
        )
        .await;
    assert_eq!(cap_code, StatusCode::OK, "{cap}");
    assert_eq!(
        cap["fields"]["mode"]["values"],
        json!(["standard", "high_resolution", "fast"])
    );
    assert_eq!(cap["fields"]["half_cut"]["supported"], true);
    assert_eq!(cap["loaded_media"]["media_name"], "HG 标签带");

    let hi_settings = json!({
        "mode": "high_resolution",
        "cut_mode": "each_label",
        "half_cut": true,
        "expected_media_type": 9,
    });
    let job_id = submit_native(
        &srv,
        &printer,
        &[test_png_b64(120, 320)],
        1,
        hi_settings,
        "pt9800-usb-hg",
    )
    .await;

    let dispatch = recv_dispatch_answering_probes(
        &mut ws,
        &raw_hg,
        RawStatusFormat::Brother32b,
        "PT-9800PCN",
        Some((0x30, 0x61)),
    )
    .await;
    assert_eq!(dispatch.transport, TransportKind::Usb);
    assert!(
        matches!(dispatch.transport_plan, TransportPlan::BrotherUsb(ref p) if p.invalidate_bytes == 200)
    );

    let resp = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .bearer_auth(&enrolled.agent_token)
        .header("X-Payload-Ticket", &dispatch.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let wire = resp.bytes().await.unwrap();
    assert!(wire[..200].iter().all(|&b| b == 0));
    assert_eq!(&wire[200..206], &[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
    assert_eq!(
        &wire[206..214],
        &[0x1b, 0x69, 0x63, 0x86, 0x09, 24, 0x00, 0x01]
    );
    assert_eq!(
        &wire[214..226],
        &[
            0x1b, 0x69, 0x4d, 0x40, 0x1b, 0x69, 0x41, 0x01, 0x1b, 0x69, 0x4b, 0x4c
        ]
    );
    assert_eq!(&wire[226..233], &[0x1b, 0x69, 0x64, 28, 0, 0x4d, 0x02]);
    assert_eq!(wire.last(), Some(&0x1a));

    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: dispatch.job_id,
            device_key: dispatch.device_key,
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&raw_hg)),
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_id).unwrap().unwrap().status == "completed" })
        .await;
}
