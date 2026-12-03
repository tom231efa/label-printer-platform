//! Platform-side local-agent USB integration tests for Brother QL-800 / QL-810W / QL-820NWB
//! (`brother_ql`) 62 mm black/red two-color printing: roll confirmation (`PUT /roll-kind`),
//! dynamic `color_capability`, pre-send validation, hardware `true -> false` reset, >8 MiB
//! bicolor source PNG unpacking, and exact byte-for-byte wire parity with LAN.

#[path = "color_models_sim/mod.rs"]
#[allow(dead_code)]
mod color_sim;
#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/usb_family_helpers.rs"]
mod helpers;

use base64::{Engine, engine::general_purpose::STANDARD};
use color_sim::{
    add_printer, call as lan_call, decode_ql_two_color_wire_page, high_entropy_png,
    rich_bicolor_test_png_b64, run_one_job, spawn_ql_bicolor_sim, test_app,
};
use harness::{
    AgentTestServer, WsClient, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use helpers::{
    download_and_verify_payload, job_confirmed_pages, probe_usb_via_api, send_progress,
    send_result, submit_native_job_with_settings, usb_device,
};
use label_printer_platform::{
    model::Printer, models, print_profiles, print_settings::PrintSettings, protocol::brother_ql,
};
use lp_agent_proto::{
    AgentInventory, BrotherNotifyMode, ExpectedMedia, IdentificationConfidence, JobOutcome,
    JobPhase, MessageBody, RawStatusFormat, TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

fn ql_status_32b(
    ql: &brother_ql::QlModel,
    media_type: u8,
    width_code: u8,
    length_code: u8,
    two_color_hw: bool,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, ql.series_code, ql.model_code, 0x30]);
    f[10] = width_code;
    f[11] = media_type;
    f[17] = length_code;
    if two_color_hw {
        f[25] = 0x80;
    }
    f
}

async fn run_lan_ql_job(
    ql: &'static brother_ql::QlModel,
    png_b64: &str,
    copies: u16,
    settings: Value,
) -> Vec<Vec<u8>> {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let media_state = Arc::new(Mutex::new((0x4A_u8, 62_u8, 0_u8, true)));
    let (endpoint, captured, _sim_task) = spawn_ql_bicolor_sim(ql, Arc::clone(&media_state)).await;

    let (st, created) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_QL,
        ql.name,
        &endpoint,
        json!(62),
    )
    .await;
    assert_eq!(st, axum::http::StatusCode::CREATED, "{created}");
    let pid = created["id"].as_str().unwrap().to_owned();

    let (ps, pbody) = lan_call(
        &router,
        tok,
        axum::http::Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(ps, axum::http::StatusCode::OK, "{pbody}");

    let (pv_st, preview) = lan_call(
        &router,
        tok,
        axum::http::Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [png_b64],
            "copies": copies,
            "settings": settings,
        })),
    )
    .await;
    assert_eq!(pv_st, axum::http::StatusCode::OK, "{preview}");

    let (enq_st, enq) = lan_call(
        &router,
        tok,
        axum::http::Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": format!("LAN {}", ql.name),
            "pages_base64": [png_b64],
            "copies": copies,
            "settings": preview["effective_settings"],
            "media_signature": preview["media_signature"],
            "target_fingerprint": preview["target_fingerprint"],
            "idempotency_key": format!("lan-{}-{}", ql.name, copies),
        })),
    )
    .await;
    assert_eq!(enq_st, axum::http::StatusCode::CREATED, "{enq}");
    let jid = enq["job"]["id"].as_str().unwrap().to_owned();

    run_one_job(&state).await;
    assert_eq!(state.store.job(&jid).unwrap().unwrap().status, "completed");
    let pages = captured.lock().unwrap().clone();
    assert_eq!(pages.len(), usize::from(copies));
    pages
}

async fn printer_row(srv: &AgentTestServer, printer_id: &str) -> Value {
    let (sc, list) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(sc, StatusCode::OK);
    list.as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == printer_id)
        .unwrap()
        .clone()
}

async fn assert_preview_rejected(
    srv: &AgentTestServer,
    printer_id: &str,
    png_b64: &str,
    settings: Value,
    expected_substr: &str,
) {
    let (st, err) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer_id,
                "pages_base64": [png_b64],
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    if !expected_substr.is_empty() {
        assert!(
            err["error"]
                .as_str()
                .unwrap_or("")
                .contains(expected_substr),
            "expected '{expected_substr}' in {err}"
        );
    }
}

async fn complete_job(
    srv: &AgentTestServer,
    ws: &mut WsClient,
    dispatch: &lp_agent_proto::JobDispatch,
    pages: usize,
    raw_status: &[u8],
) {
    send_result(
        ws,
        &dispatch.job_id,
        &dispatch.device_key,
        JobOutcome::Completed,
        false,
        pages,
        Some(pages),
        pages,
        None,
        None,
        Some(raw_status),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .job(&dispatch.job_id)
            .unwrap()
            .unwrap()
            .status
            == "completed"
    })
    .await;
}

async fn register_ql8xx_trio(
    srv: &AgentTestServer,
    ws: &mut WsClient,
    tag: &str,
    ql820_hw_bicolor: bool,
) -> (Printer, Printer, Printer) {
    let specs = [
        (
            &brother_ql::QL_800,
            0x209B_u16,
            format!("04f9-209b-sn-{tag}800"),
            false,
        ),
        (
            &brother_ql::QL_810W,
            0x209C_u16,
            format!("04f9-209c-sn-{tag}810"),
            false,
        ),
        (
            &brother_ql::QL_820NWB,
            0x209D_u16,
            format!("04f9-209d-sn-{tag}820"),
            ql820_hw_bicolor,
        ),
    ];
    let devices = specs
        .iter()
        .map(|(ql, pid, key, _)| {
            usb_device(
                key,
                Some(*pid),
                Some(models::ADAPTER_BROTHER_QL),
                Some(ql.name),
                IdentificationConfidence::Confirmed,
                false,
            )
        })
        .collect();
    send_env(
        ws,
        None,
        MessageBody::AgentInventory(AgentInventory { devices }),
    )
    .await;

    for _ in 0..3 {
        let env = recv_env(ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected initial DeviceProbe, got {:?}", env.payload);
        };
        let (ql, _, _, hw) = specs
            .iter()
            .find(|(_, _, k, _)| *k == req.device_key)
            .unwrap();
        send_env(
            ws,
            env.req_id,
            ok_probe_result(
                req.device_key,
                &ql_status_32b(ql, 0x4A, 62, 0, *hw),
                RawStatusFormat::Brother32b,
                ql.name,
                Some((ql.series_code, ql.model_code)),
            ),
        )
        .await;
    }
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 3 && list.iter().all(|p| p.status == "ready")
    })
    .await;
    let list = srv.state.store.printers().unwrap();
    let find = |m: &str| list.iter().find(|p| p.config.model == m).unwrap().clone();
    (find("QL-800"), find("QL-810W"), find("QL-820NWB"))
}

#[tokio::test]
async fn ql_agent_usb_roll_confirmation_capabilities_validation_and_persistence() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql-bicolor-cap-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "ql-bicolor-cap-host")
        .await;

    let ql800 = &brother_ql::QL_800;
    let ql810 = &brother_ql::QL_810W;
    let (p800, p810, p820) = register_ql8xx_trio(&srv, &mut ws, "C", false).await;
    let (p800, p810, p820) = (&p800, &p810, &p820);

    // 1. All 3 agent USB QL-8xx printers report identical unconfirmed 62 mm state across all endpoints.
    let (sc, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(sc, StatusCode::OK);
    let (oc, overview) = srv.admin(Method::GET, "/api/overview", None).await;
    assert_eq!(oc, StatusCode::OK);
    for p in [p800, p810, p820] {
        let row = plist
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == p.id)
            .unwrap();
        assert_eq!(row["color_capability"], "monochrome_1bit");
        assert_eq!(row["roll_media_kind"], "unknown");
        assert_eq!(row["roll_media_confirmable"], true);

        let ov = overview["printers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == p.id)
            .unwrap();
        assert_eq!(ov["color_capability"], "monochrome_1bit");
        assert_eq!(ov["roll_media_confirmable"], true);

        let (cc, caps) = srv
            .admin(
                Method::GET,
                format!("/api/printers/{}/print-capabilities", p.id),
                None,
            )
            .await;
        assert_eq!(cc, StatusCode::OK, "{caps}");
        assert_eq!(caps["color_capability"], "monochrome_1bit");
        assert_eq!(caps["roll_media_kind"], "unknown");
        assert_eq!(caps["roll_media_confirmable"], true);
        assert_eq!(caps["limits"]["max_source_bytes"], 20 * 1024 * 1024);
        assert_eq!(caps["limits"]["max_png_bytes"], 8 * 1024 * 1024);
    }

    let png_b64 = rich_bicolor_test_png_b64(240, 696);
    let bi_std = json!({ "mode": "standard", "cut_mode": "each_label", "two_color": true });

    // 2. Unconfirmed 62 mm roll rejects two_color=true with the exact same error as LAN.
    assert_preview_rejected(
        &srv,
        &p800.id,
        &png_b64,
        bi_std.clone(),
        "请先确认已装载 62 mm 黑红卷",
    )
    .await;

    // 3. Confirm dk_2205_mono -> stays monochrome_1bit and rejects two_color=true.
    let (rc, rbody) = srv
        .admin(
            Method::PUT,
            format!("/api/printers/{}/roll-kind", p800.id),
            Some(json!({ "roll_media_kind": "dk_2205_mono" })),
        )
        .await;
    assert_eq!(rc, StatusCode::OK, "{rbody}");
    assert_eq!(rbody["color_capability"], "monochrome_1bit");
    assert_eq!(rbody["roll_media_kind"], "dk_2205_mono");
    assert_preview_rejected(
        &srv,
        &p800.id,
        &png_b64,
        bi_std.clone(),
        "当前为黑白卷，不可黑红打印",
    )
    .await;

    // 4. Confirm dk_2251_bicolor -> switches to bicolor_black_red and unlocks 40 MiB/16 MiB budget.
    let (rc, rbody) = srv
        .admin(
            Method::PUT,
            format!("/api/printers/{}/roll-kind", p800.id),
            Some(json!({ "roll_media_kind": "dk_2251_bicolor" })),
        )
        .await;
    assert_eq!(rc, StatusCode::OK, "{rbody}");
    assert_eq!(rbody["color_capability"], "bicolor_black_red");
    assert_eq!(rbody["roll_media_kind"], "dk_2251_bicolor");

    // Persists across subsequent agent USB re-probe returning 62 mm with byte 25 = 0x00.
    let (pc, pbody) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p800.id,
        models::ADAPTER_BROTHER_QL,
        &ql_status_32b(ql800, 0x4A, 62, 0, false),
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(pc, StatusCode::OK, "{pbody}");
    let row800 = printer_row(&srv, &p800.id).await;
    assert_eq!(row800["color_capability"], "bicolor_black_red");
    assert_eq!(row800["roll_media_kind"], "dk_2251_bicolor");

    let (cc, caps) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p800.id),
            None,
        )
        .await;
    assert_eq!(cc, StatusCode::OK, "{caps}");
    assert_eq!(caps["color_capability"], "bicolor_black_red");
    assert_eq!(caps["limits"]["max_source_bytes"], 40 * 1024 * 1024);
    assert_eq!(caps["limits"]["max_png_bytes"], 16 * 1024 * 1024);

    // Rejects high_resolution and high_quality in two-color mode (exact parity with LAN).
    for mode in ["high_resolution", "high_quality"] {
        assert_preview_rejected(
            &srv,
            &p800.id,
            &png_b64,
            json!({ "mode": mode, "cut_mode": "each_label", "two_color": true }),
            "",
        )
        .await;
    }

    // Swapping to 29x90 die-cut resets roll_media_kind and rejects two_color=true.
    let (pc, pbody) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p800.id,
        models::ADAPTER_BROTHER_QL,
        &ql_status_32b(ql800, 0x4B, 29, 90, false),
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(pc, StatusCode::OK, "{pbody}");
    let row800_dc = printer_row(&srv, &p800.id).await;
    assert_eq!(row800_dc["roll_media_kind"], "unknown");
    assert_eq!(row800_dc["roll_media_confirmable"], false);
    assert_eq!(row800_dc["color_capability"], "monochrome_1bit");
    assert_preview_rejected(
        &srv,
        &p800.id,
        &png_b64,
        bi_std,
        "仅 62 mm 连续卷支持黑红打印",
    )
    .await;

    // 5. Hardware-detected DK-2251 (byte 25 = 0x80) automatically enables bicolor_black_red;
    // swapping directly to a 62 mm roll with byte 25 = 0x00 must reset roll_media_kind to unknown.
    let (pc, pbody) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p810.id,
        models::ADAPTER_BROTHER_QL,
        &ql_status_32b(ql810, 0x4A, 62, 0, true),
        RawStatusFormat::Brother32b,
        "QL-810W",
        Some((ql810.series_code, ql810.model_code)),
    )
    .await;
    assert_eq!(pc, StatusCode::OK, "{pbody}");
    let row810_hw = printer_row(&srv, &p810.id).await;
    assert_eq!(row810_hw["color_capability"], "bicolor_black_red");
    assert_eq!(row810_hw["roll_media_kind"], "dk_2251_bicolor");
    assert_eq!(
        row810_hw["capabilities"]["loaded_media"]["two_color_detected"],
        true
    );

    let (pc, pbody) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p810.id,
        models::ADAPTER_BROTHER_QL,
        &ql_status_32b(ql810, 0x4A, 62, 0, false),
        RawStatusFormat::Brother32b,
        "QL-810W",
        Some((ql810.series_code, ql810.model_code)),
    )
    .await;
    assert_eq!(pc, StatusCode::OK, "{pbody}");
    let row810_reset = printer_row(&srv, &p810.id).await;
    assert_eq!(row810_reset["roll_media_kind"], "unknown");
    assert_eq!(row810_reset["color_capability"], "monochrome_1bit");
}

#[tokio::test]
async fn ql_agent_usb_bicolor_wire_bytes_match_lan_for_ql800_ql810w_ql820nwb() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql-bicolor-wire-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "ql-bicolor-wire-host")
        .await;

    let ql800 = &brother_ql::QL_800;
    let ql810 = &brother_ql::QL_810W;
    let ql820 = &brother_ql::QL_820NWB;
    let raw800 = ql_status_32b(ql800, 0x4A, 62, 0, false);
    let raw810 = ql_status_32b(ql810, 0x4A, 62, 0, false);
    let raw820_hw = ql_status_32b(ql820, 0x4A, 62, 0, true);
    let (p800, p810, p820) = register_ql8xx_trio(&srv, &mut ws, "W", true).await;

    for pid in [&p800.id, &p810.id] {
        let (rc, rbody) = srv
            .admin(
                Method::PUT,
                format!("/api/printers/{pid}/roll-kind"),
                Some(json!({ "roll_media_kind": "dk_2251_bicolor" })),
            )
            .await;
        assert_eq!(rc, StatusCode::OK, "{rbody}");
    }

    let png_b64 = rich_bicolor_test_png_b64(360, 696);
    let png_raw = STANDARD.decode(&png_b64).unwrap();

    // 1. QL-800 (USB-only, uncompressed two-color, 2 copies, manual confirmation).
    let (jid800, preview800) = submit_native_job_with_settings(
        &srv,
        &p800.id,
        std::slice::from_ref(&png_b64),
        2,
        json!({ "mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": false, "mirror": false }),
        "ql800-bi-1",
    )
    .await;
    let d800 = recv_dispatch_answering_probes(
        &mut ws,
        &raw800,
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(d800.job_id, jid800);
    assert_eq!(d800.total_pages, 2);
    match &d800.expected_media {
        Some(ExpectedMedia::BrotherQl(exp)) => {
            assert!(!exp.require_two_color_detected);
            assert_eq!(exp.media_width_code, 62);
        }
        other => panic!("expected BrotherQl expected_media, got {other:?}"),
    }
    let ranges800 = match &d800.transport_plan {
        TransportPlan::BrotherQlUsb(plan) => {
            assert_eq!(plan.notify_mode, BrotherNotifyMode::ThreeFramePerPage);
            plan.pages.clone()
        }
        other => panic!("expected BrotherQlUsb plan, got {other:?}"),
    };
    let blob800 = download_and_verify_payload(&srv, &enrolled.agent_token, &d800).await;
    let p800_latest = srv.state.store.printer(&p800.id).unwrap().unwrap();
    let eff800: PrintSettings =
        serde_json::from_value(preview800["effective_settings"].clone()).unwrap();
    let (media62, mut opts800) = print_profiles::ql_options(&eff800, &p800_latest).unwrap();
    opts800.auto_status_notify = true;
    opts800.copies = 1;
    let expected_800 =
        brother_ql::encode_job(ql800, &[&png_raw, &png_raw], media62, &opts800).unwrap();
    assert_eq!(ranges800.len(), 2);
    for (idx, r) in ranges800.iter().enumerate() {
        let page = &blob800[r.offset..r.offset + r.len];
        assert_eq!(page, expected_800.pages[idx].as_slice());
        assert!(
            !page.windows(2).any(|w| w == [0x4D, 0x02]),
            "QL-800 must NOT emit TIFF M 02"
        );
        let (_, black, red, esc_k) = decode_ql_two_color_wire_page(page, 696, 12, 90);
        assert_ne!(esc_k & 0x01, 0, "ESC i K bit 0 must enable two-color");
        assert!(black.contains(&1));
        assert!(red.contains(&1));
    }
    send_progress(
        &mut ws,
        &d800.job_id,
        &d800.device_key,
        JobPhase::WritingStarted,
        0,
        1,
        2,
    )
    .await;
    send_result(
        &mut ws,
        &d800.job_id,
        &d800.device_key,
        JobOutcome::Completed,
        false,
        2,
        Some(2),
        2,
        None,
        None,
        Some(&raw800),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&jid800).unwrap().unwrap().status == "completed" })
        .await;
    assert_eq!(
        job_confirmed_pages(&srv.state.store.job(&jid800).unwrap().unwrap()),
        Some(2)
    );

    // Monochrome regression on confirmed DK-2251 roll: succeeds with soft warning & ESC i K bit 0 == 0.
    let mono_png_b64 = test_png_b64(240, 696);
    let (jid800_mono, pv_mono) = submit_native_job_with_settings(
        &srv,
        &p800.id,
        &[mono_png_b64],
        1,
        json!({ "mode": "standard", "cut_mode": "each_label" }),
        "ql800-mono-on-bi",
    )
    .await;
    assert!(
        pv_mono["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("黑红卷"))
    );
    let d_mono = recv_dispatch_answering_probes(
        &mut ws,
        &raw800,
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(d_mono.job_id, jid800_mono);
    let blob_mono = download_and_verify_payload(&srv, &enrolled.agent_token, &d_mono).await;
    assert!(
        !blob_mono
            .windows(4)
            .any(|w| w[0..3] == [0x1B, 0x69, 0x4B] && (w[3] & 0x01) != 0)
    );
    complete_job(&srv, &mut ws, &d_mono, 1, &raw800).await;

    // 2. QL-810W (dither + mirror, manual confirm) & QL-820NWB (threshold, 2 copies, hardware 0x80):
    // Assert exact byte-for-byte equality with two-way TCP LAN simulator.
    for (ql, printer, raw_status, copies, settings, expect_hw_req, key) in [
        (
            ql810,
            &p810,
            &raw810,
            1_u16,
            json!({ "mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": true, "mirror": true }),
            false,
            "ql810-bi-dither",
        ),
        (
            ql820,
            &p820,
            &raw820_hw,
            2_u16,
            json!({ "mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": false, "mirror": false }),
            true,
            "ql820-bi-hw",
        ),
    ] {
        let lan_pages = run_lan_ql_job(ql, &png_b64, copies, settings.clone()).await;
        let (jid, _) = submit_native_job_with_settings(
            &srv,
            &printer.id,
            std::slice::from_ref(&png_b64),
            copies,
            settings,
            key,
        )
        .await;
        let dispatch = recv_dispatch_answering_probes(
            &mut ws,
            raw_status,
            RawStatusFormat::Brother32b,
            ql.name,
            Some((ql.series_code, ql.model_code)),
        )
        .await;
        assert_eq!(dispatch.job_id, jid);
        match &dispatch.expected_media {
            Some(ExpectedMedia::BrotherQl(exp)) => {
                assert_eq!(exp.require_two_color_detected, expect_hw_req)
            }
            other => panic!("expected BrotherQl expected_media, got {other:?}"),
        }
        let ranges = match &dispatch.transport_plan {
            TransportPlan::BrotherQlUsb(plan) => plan.pages.clone(),
            other => panic!("expected BrotherQlUsb plan, got {other:?}"),
        };
        let blob = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
        assert_eq!(ranges.len(), lan_pages.len());
        for (idx, r) in ranges.iter().enumerate() {
            let usb_page = &blob[r.offset..r.offset + r.len];
            assert_eq!(
                usb_page,
                lan_pages[idx].as_slice(),
                "{} page {idx} must match LAN byte-for-byte",
                ql.name
            );
            assert!(usb_page.windows(2).any(|w| w == [0x4D, 0x02]));
            assert!(usb_page.windows(4).any(|w| w == [0x1B, 0x69, 0x21, 0x00]));
        }
        complete_job(&srv, &mut ws, &dispatch, usize::from(copies), raw_status).await;
    }
}

#[tokio::test]
async fn ql_agent_usb_bicolor_accepts_source_png_above_monochrome_8mib_limit() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql-bicolor-8m-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "ql-bicolor-8m-host")
        .await;

    let ql820 = &brother_ql::QL_820NWB;
    let raw820_hw = ql_status_32b(ql820, 0x4A, 62, 0, true);
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(
                "04f9-209d-sn-BIG8M",
                Some(0x209D),
                Some(models::ADAPTER_BROTHER_QL),
                Some("QL-820NWB"),
                IdentificationConfidence::Confirmed,
                false,
            )],
        }),
    )
    .await;
    let env = recv_env(&mut ws).await;
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            "04f9-209d-sn-BIG8M",
            &raw820_hw,
            RawStatusFormat::Brother32b,
            "QL-820NWB",
            Some((ql820.series_code, ql820.model_code)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printers()
            .unwrap()
            .first()
            .is_some_and(|p| p.status == "ready")
    })
    .await;
    let p820 = srv.state.store.printers().unwrap().remove(0);

    // High-entropy 696 px-tall PNG > 8 MiB (above mono limit, within 16 MiB bicolor budget).
    let big_png = high_entropy_png(4100, 696, 99);
    assert!(big_png.len() > 8 * 1024 * 1024 && big_png.len() <= 16 * 1024 * 1024);
    let big_b64 = STANDARD.encode(&big_png);

    let (jid, _) = submit_native_job_with_settings(
        &srv,
        &p820.id,
        &[big_b64],
        1,
        json!({ "mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": false }),
        "ql820-big-png",
    )
    .await;
    let dispatch = recv_dispatch_answering_probes(
        &mut ws,
        &raw820_hw,
        RawStatusFormat::Brother32b,
        "QL-820NWB",
        Some((ql820.series_code, ql820.model_code)),
    )
    .await;
    assert_eq!(dispatch.job_id, jid);
    let blob = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
    assert!(!blob.is_empty());

    complete_job(&srv, &mut ws, &dispatch, 1, &raw820_hw).await;
}
