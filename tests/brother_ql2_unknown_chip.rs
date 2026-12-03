//! End-to-end integration tests for Brother next-generation QL2 (`brother_ql2`) direct printing
//! with catalog-unknown BSON media chips across both direct LAN (`native_dispatch` + TCP loopback)
//! and local agent (USB DC1 chip + WebSocket dispatch) paths.
#[allow(dead_code)]
mod brother_ql2_sim;
#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/usb_family_helpers.rs"]
mod helpers;

use axum::http::{Method as AxumMethod, StatusCode as AxumStatus};
use base64::{Engine, engine::general_purpose::STANDARD};
use brother_ql2_sim::{
    Ql2SimState, add_printer, call, confirmed_pages, native_job_body, png_b64, preview_req,
    run_one_job, spawn_ql2_sim, test_app,
};
use harness::{AgentTestServer, WsClient, recv_env, send_env, test_png_b64, wait_until};
use helpers::{
    download_and_verify_payload, send_result, submit_native_job_with_settings, usb_device,
};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    label_types,
    model::{Printer, PrinterInput},
    models, native_dispatch, print_configuration, print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_ql2::{
        self, QL_2110, QL_2150NWB, QL2_SERIES_CODE, Ql2Compression, Ql2LoadedChipMedia,
        Ql2MediaChipV1, Ql2Model, Ql2Status,
    },
};
use lp_agent_proto::{
    AgentInventory, DeviceProbeResult, ExpectedMedia, IdentificationConfidence, JobDispatch,
    JobOutcome, MessageBody, RawStatusFormat,
};
use reqwest::{Method as ReqMethod, StatusCode as ReqStatus};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
};

fn build_unknown_chip(
    paper_size_id: u16,
    name: &str,
    style: (u8, u8),
    dims: (u8, u8),
    header: [i16; 6],
    feeder: [u16; 6],
) -> Ql2MediaChipV1 {
    let (shape, color) = style;
    let (width_mm, length_mm) = dims;
    Ql2MediaChipV1 {
        paper_size_id,
        product_name_mm: name.into(),
        product_name_inch: name.into(),
        tape_width_cent_inch: (f64::from(width_mm) * 100.0 / 25.4).round() as u16,
        tape_length_cent_inch: (f64::from(length_mm) * 100.0 / 25.4).round() as u16,
        media_total_length_mm: 15_240,
        media_constraints: 0,
        media_shape_type: shape,
        effective_print_width_cent_mm: 6_098,
        head_dot_count: 720,
        media_color_type: color,
        text_color_1_rgb: [0, 0, 0],
        text_color_2_rgb: if color == 1 { [255, 0, 0] } else { [0, 0, 0] },
        background_color_rgb: [255, 255, 255],
        header_paper_begin_cent_mm: 0,
        header_printable_begin_cent_mm: 0,
        header_guarantee_begin_cent_mm: 0,
        header_guarantee_end_cent_mm: 0,
        header_printable_end_cent_mm: 0,
        header_paper_end_cent_mm: 0,
        header_paper_begin_dot: header[0],
        header_printable_begin_dot: header[1],
        header_guarantee_begin_dot: header[2],
        header_guarantee_end_dot: header[3],
        header_printable_end_dot: header[4],
        header_paper_end_dot: header[5],
        feeder_paper_begin_cent_mm: 0,
        feeder_printable_begin_cent_mm: 0,
        feeder_guarantee_begin_cent_mm: 0,
        feeder_guarantee_end_cent_mm: 0,
        feeder_printable_end_cent_mm: 0,
        feeder_paper_end_cent_mm: 0,
        approximate_label_gap_cent_mm: 300,
        feeder_paper_begin_dot: feeder[0],
        feeder_printable_begin_dot: feeder[1],
        feeder_guarantee_begin_dot: feeder[2],
        feeder_guarantee_end_dot: feeder[3],
        feeder_printable_end_dot: feeder[4],
        feeder_paper_end_dot: feeder[5],
        manufacturer_id: 1,
        tape_width_mm: width_mm,
        tape_length_mm: length_mm,
    }
}

fn raw_status_32b(model_code: u8, media_type: u8, width: u8, length: u8, mode9: bool) -> Vec<u8> {
    let mut f = vec![0_u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, QL2_SERIES_CODE, model_code, 0x30]);
    f[10] = width;
    f[11] = media_type;
    f[15] = u8::from(mode9);
    f[16] = 0x55; // 85.0% remaining
    f[17] = length;
    f[25] = 0x01;
    f
}

fn observation_value(
    ql2: &Ql2Model,
    status: &Ql2Status,
    chip: Option<&Ql2LoadedChipMedia>,
) -> (String, Value) {
    let summary = brother_ql2::summarize_with_loaded_chip(status, chip);
    let chip_media = summary
        .loaded_media
        .matched_code
        .is_none()
        .then(|| chip.and_then(|c| brother_ql2::chip_media_for_status(status, ql2, c).ok()))
        .flatten();
    let mut loaded_media = serde_json::to_value(&summary.loaded_media).unwrap();
    if let Some(m) = chip_media {
        loaded_media["shape"] = json!(m.shape);
        loaded_media["two_color_capable"] =
            json!(m.two_color_capable && ql2.options.two_color_black_red);
        loaded_media["chip_supported"] = json!(true);
    } else {
        loaded_media["two_color_capable"] = json!(false);
    }
    loaded_media["two_color_detected"] = json!(summary.loaded_media.two_color_roll);
    let mut cap = serde_json::to_value(status).unwrap();
    cap["source"] = json!("brother_ql2_status");
    cap["model_name"] = json!(summary.model_name);
    cap["document_formats"] = json!(["image/png"]);
    cap["resolution_dpi"] = json!(ql2.head_dpi);
    cap["supports_mode9"] = json!(summary.supports_mode9);
    cap["remaining_percent"] = json!(summary.remaining_percent);
    cap["loaded_media"] = loaded_media;
    if let Some(c) = chip {
        cap["media_chip"] = serde_json::to_value(c).unwrap();
    }
    cap["native_print_allowed"] = json!(summary.can_print);
    cap["device_state"] = serde_json::to_value(&summary.device_state).unwrap();
    (summary.device_state.category, cap)
}

fn solid_black_png(width: u32, height: u32) -> Vec<u8> {
    let img = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn find_esc_i_z(bytes: &[u8]) -> [u8; 13] {
    let pos = bytes
        .windows(3)
        .position(|w| w == [0x1B, 0x69, 0x7A])
        .expect("ESC i z command");
    bytes[pos..pos + 13].try_into().unwrap()
}

fn find_esc_i_d(bytes: &[u8]) -> u16 {
    let pos = bytes
        .windows(3)
        .position(|w| w == [0x1B, 0x69, 0x64])
        .expect("ESC i d command");
    u16::from_le_bytes([bytes[pos + 3], bytes[pos + 4]])
}

fn ok_ql2_probe_result(
    device_key: impl Into<String>,
    raw_status: &[u8],
    raw_chip_dc1: Option<&[u8]>,
    model_hint: &str,
    model_code: u8,
) -> MessageBody {
    MessageBody::DeviceProbeResult(DeviceProbeResult {
        device_key: device_key.into(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(STANDARD.encode(raw_status)),
        raw_media_chip_b64: raw_chip_dc1.map(|b| STANDARD.encode(b)),
        status_format: Some(RawStatusFormat::Brother32b),
        model_hint: Some(model_hint.into()),
        series_code: Some(QL2_SERIES_CODE),
        model_code: Some(model_code),
        editor_lite: false,
        observed_at: label_printer_platform::model::now(),
    })
}

async fn recv_ql2_dispatch_answering_probes(
    ws: &mut WsClient,
    raw_status: &[u8],
    raw_chip_dc1: Option<&[u8]>,
    model_hint: &str,
    model_code: u8,
) -> JobDispatch {
    loop {
        let env = recv_env(ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
                send_env(
                    ws,
                    env.req_id,
                    ok_ql2_probe_result(
                        req.device_key,
                        raw_status,
                        raw_chip_dc1,
                        model_hint,
                        model_code,
                    ),
                )
                .await;
            }
            MessageBody::JobDispatch(d) => return d,
            other => panic!("expected DeviceProbe or JobDispatch, got {other:?}"),
        }
    }
}

#[test]
fn unknown_chip_profile_encoder_parity_round_mask_wristband_tails_and_corrupt_rejection() {
    let input = PrinterInput {
        name: "QL-2150NWB".into(),
        manufacturer: "Brother".into(),
        model: "QL-2150NWB".into(),
        location: String::new(),
        adapter: models::ADAPTER_BROTHER_QL2.into(),
        endpoint: "tcp://127.0.0.1:9100".into(),
        web_url: None,
        media_width_mm: Some(62),
        enabled: true,
    };

    // 1. Unknown 36 mm round die-cut chip: profile == encoder geometry, RoundMask clears corners.
    let round_chip = build_unknown_chip(
        960,
        "36mm Round Custom",
        (2, 0), // Round
        (36, 36),
        [0, 10, 18, 408, 416, 426],
        [0, 18, 35, 425, 442, 460],
    );
    let round_summary = round_chip.summarize(Some(&QL_2150NWB));
    let round_status = brother_ql2::parse_status_slice(&raw_status_32b(
        QL_2150NWB.model_code,
        0x4B,
        36,
        36,
        false,
    ))
    .unwrap();
    let (cls, cap) = observation_value(&QL_2150NWB, &round_status, Some(&round_summary));
    assert_eq!(cls, "ready");
    assert_eq!(cap["native_print_allowed"], true);
    assert_eq!(cap["loaded_media"]["chip_supported"], true);
    assert_eq!(cap["loaded_media"]["shape"], "round");

    let printer = Printer {
        id: "p-round".into(),
        config: input.clone(),
        status: cls,
        last_error: None,
        last_seen: Some(100),
        capabilities: cap,
        created_at: 1,
    };
    assert_eq!(label_types::media(&printer)["recognized"], true);

    let (resolved, prof) = print_profiles::resolve(&printer, PrintSettings::default()).unwrap();
    assert_eq!(resolved.media_code, None);
    assert!(prof.dynamic_geometry);
    assert_eq!(prof.printable_height_points, 390);
    assert_eq!(prof.min_length_dots, 390);
    assert_eq!(prof.max_length_dots, 390);
    assert_eq!(prof.margin_dots, 0);
    assert_eq!(prof.media_shape.as_deref(), Some("round"));
    assert_eq!(
        prof.label_shape.as_ref().map(|s| s.kind),
        Some(print_profiles::LabelShapeKind::Round)
    );
    assert!(print_profiles::validate_media(&printer, &resolved).is_ok());

    // Encode a 390x390 PNG with black corners (outside inscribed circle) + black center:
    // ESC i z carries (0x0B, 36, 36, 390), line x=0 is blank ('Z' = 0x5A) because RoundMask clears
    // the corners, while the stream contains 'g' (0x67) for the printed center pixel.
    let (media, mut opts) = print_profiles::ql2_options(&resolved, &printer).unwrap();
    opts.compression = Ql2Compression::Tiff;
    let mut round_img = RgbaImage::from_pixel(390, 390, Rgba([255, 255, 255, 255]));
    for (x, y) in [(0, 0), (0, 389), (389, 0), (389, 389), (195, 195)] {
        round_img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
    }
    let mut round_png_buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(round_img)
        .write_to(&mut round_png_buf, ImageFormat::Png)
        .unwrap();
    let black = round_png_buf.into_inner();
    let encoded = brother_ql2::encode_job(&QL_2150NWB, &[&black], &media, &opts).unwrap();
    let esc_z = find_esc_i_z(&encoded.pages[0]);
    assert_eq!(esc_z[3], 0x8E); // PI_RECOVER | PI_LENGTH | PI_WIDTH | PI_KIND
    assert_eq!(esc_z[4], 0x0B);
    assert_eq!(esc_z[5], 36);
    assert_eq!(esc_z[6], 36);
    assert_eq!(u32::from_le_bytes(esc_z[7..11].try_into().unwrap()), 390);
    assert_eq!(esc_z[12], 0x00); // energy_up = false
    assert_eq!(find_esc_i_d(&encoded.pages[0]), 0);
    let color_info_end = encoded.pages[0]
        .windows(7)
        .position(|w| w == [0x1B, 0x69, 0x43, 0x01, 0xFF, 0xFF, 0xFF])
        .unwrap()
        + 7;
    assert_eq!(
        encoded.pages[0][color_info_end], 0x5A,
        "unknown round chip must apply RoundMask to corner pixels"
    );
    assert!(
        encoded.pages[0][color_info_end..].contains(&b'g'),
        "center pixel inside inscribed circle must be emitted"
    );

    // 2. Unknown wristband chip carries exact leading & trailing tails from feeder geometry_dots.
    let wb_chip = build_unknown_chip(
        961,
        "28x240 Event Wristband",
        (4, 0), // Wristband
        (28, 240),
        [0, 12, 12, 292, 304, 330],
        [0, 300, 708, 2208, 2300, 2834],
    )
    .summarize(Some(&QL_2150NWB));
    let wb_status = brother_ql2::parse_status_slice(&raw_status_32b(
        QL_2150NWB.model_code,
        0x4B,
        28,
        240,
        true,
    ))
    .unwrap();
    let (wb_cls, wb_cap) = observation_value(&QL_2150NWB, &wb_status, Some(&wb_chip));
    let wb_printer = Printer {
        id: "p-wb".into(),
        config: input.clone(),
        status: wb_cls,
        last_error: None,
        last_seen: Some(100),
        capabilities: wb_cap,
        created_at: 1,
    };
    let (_, wb_prof) = print_profiles::resolve(&wb_printer, PrintSettings::default()).unwrap();
    let tails = wb_prof
        .label_shape
        .as_ref()
        .and_then(|s| s.tails.as_ref())
        .expect("wristband tails");
    assert_eq!(tails.leading_mm, Some(59.94));
    assert_eq!(tails.trailing_mm, Some(53.0));

    // 3. Unknown continuous chip with custom leading margin (50 dots @ 300 dpi -> 100 @ 600 dpi).
    let cont_chip = build_unknown_chip(
        962,
        "44mm Custom Continuous",
        (1, 0),
        (44, 0),
        [-6, 0, 12, 492, 504, 514],
        [0, 50, 50, 11_811, 11_811, 11_861],
    )
    .summarize(Some(&QL_2150NWB));
    let cont_status =
        brother_ql2::parse_status_slice(&raw_status_32b(QL_2150NWB.model_code, 0x4A, 44, 0, true))
            .unwrap();
    let (c_cls, c_cap) = observation_value(&QL_2150NWB, &cont_status, Some(&cont_chip));
    let c_printer = Printer {
        id: "p-cont".into(),
        config: input.clone(),
        status: c_cls,
        last_error: None,
        last_seen: Some(100),
        capabilities: c_cap,
        created_at: 1,
    };
    let (c_set, c_prof) = print_profiles::resolve(&c_printer, PrintSettings::default()).unwrap();
    assert_eq!(c_prof.min_margin_dots, 50);
    assert_eq!(c_prof.margin_dots, 50);
    assert_eq!(c_prof.printable_height_points, 480);
    let (c_media, c_opts) = print_profiles::ql2_options(&c_set, &c_printer).unwrap();
    let c_png = solid_black_png(200, 480);
    let c_enc = brother_ql2::encode_job(&QL_2150NWB, &[&c_png], &c_media, &c_opts).unwrap();
    assert_eq!(find_esc_i_d(&c_enc.pages[0]), 50);

    // print_automation adopts unknown chip cleanly without filling empty media_code.
    let proposed = print_configuration::proposal(
        &c_printer,
        "device",
        None,
        None,
        &print_configuration::ContentHints::default(),
    )
    .unwrap();
    assert_eq!(proposed["apply_allowed"], true);
    assert!(proposed["proposed_settings"]["media_code"].is_null());

    // 4. Incomplete / contradictory chip is rejected cleanly and NEVER falls back to 62 mm.
    let mut bad_summary = round_summary;
    bad_summary.geometry_dots = None;
    let (bad_cls, bad_cap) = observation_value(&QL_2150NWB, &round_status, Some(&bad_summary));
    assert_eq!(bad_cls, "stopped");
    assert_eq!(bad_cap["native_print_allowed"], false);
    let bad_printer = Printer {
        id: "p-bad".into(),
        config: input,
        status: bad_cls,
        last_error: None,
        last_seen: Some(100),
        capabilities: bad_cap,
        created_at: 1,
    };
    assert_eq!(label_types::media(&bad_printer)["recognized"], false);
    assert!(print_profiles::ql2_options(&PrintSettings::default(), &bad_printer).is_err());
    assert!(print_profiles::resolve(&bad_printer, PrintSettings::default()).is_err());
    assert!(
        native_dispatch::plan_adapter(
            &bad_printer,
            &[(390, 390, black.len())],
            &[0],
            1,
            &PrintSettings::default(),
        )
        .is_err()
    );
    let bad_caps = print_profiles::capabilities(&bad_printer).unwrap();
    assert!(
        bad_caps["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().is_some_and(|s| s.contains("芯片耗材不可用")))
    );
}

#[tokio::test]
async fn direct_lan_unknown_chip_end_to_end_preview_plan_and_tcp_print() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let sim_state = Arc::new(Mutex::new(Ql2SimState::die_cut(40, 30, true)));
    let sim = spawn_ql2_sim(&QL_2150NWB, sim_state).await;

    let (st, created) = add_printer(
        &router,
        tok,
        "brother_ql2",
        "QL-2150NWB",
        &sim.endpoint,
        json!(62),
    )
    .await;
    assert_eq!(st, AxumStatus::CREATED);
    let pid = created["id"].as_str().unwrap().to_owned();
    let printer = state.store.printer(&pid).unwrap().unwrap();

    // Record SNMP-equivalent probed observation (status 40x30 die-cut + unknown BSON chip).
    let chip = build_unknown_chip(
        970,
        "40×30 mm 新款价签",
        (5, 0), // PriceTag
        (40, 30),
        [0, 12, 20, 440, 448, 460],
        [0, 20, 35, 335, 350, 370],
    )
    .summarize(Some(&QL_2150NWB));
    let status =
        brother_ql2::parse_status_slice(&raw_status_32b(QL_2150NWB.model_code, 0x4B, 40, 30, true))
            .unwrap();
    let (obs_cls, obs_cap) = observation_value(&QL_2150NWB, &status, Some(&chip));
    assert_eq!(obs_cls, "ready");
    state
        .store
        .probe_result(
            &pid,
            &printer.config.target_fingerprint(),
            &obs_cls,
            Some(obs_cap),
            None,
        )
        .unwrap();

    let (st, caps) = call(
        &router,
        tok,
        AxumMethod::GET,
        &format!("/api/printers/{pid}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(st, AxumStatus::OK);
    assert_eq!(caps["loaded_media"]["recognized"], true);
    assert_eq!(caps["modes"][0]["dynamic_geometry"], true);
    assert_eq!(caps["modes"][0]["printable_height_points"], 420);
    assert_eq!(caps["modes"][0]["min_length_dots"], 300);
    assert_eq!(caps["modes"][0]["max_length_dots"], 300);

    // Wrong image height (697 from 62mm) is rejected; exact chip image (300x420) previews & prints!
    let img_wrong = png_b64(300, 697);
    let (st, _) = preview_req(
        &router,
        tok,
        &pid,
        &img_wrong,
        1,
        json!({"mode": "standard", "cut_mode": "each_label"}),
    )
    .await;
    assert_eq!(st, AxumStatus::BAD_REQUEST);

    let img_ok = png_b64(300, 420);
    let (st, prev) = preview_req(
        &router,
        tok,
        &pid,
        &img_ok,
        1,
        json!({"mode": "standard", "cut_mode": "each_label"}),
    )
    .await;
    assert_eq!(st, AxumStatus::OK, "{prev}");
    assert!(prev["effective_settings"]["media_code"].is_null());
    assert!(prev["media_signature"].as_str().is_some());

    // 1. Direct LAN dispatch (native_dispatch::plan_adapter + print_adapter) with the probed chip
    //    observation completes cleanly against the loopback TCP simulator and transmits exact
    //    ESC i z (0x0B, 40, 30, 300) and ESC i d (0) commands.
    let latest = state.store.printer(&pid).unwrap().unwrap();
    let eff: PrintSettings = serde_json::from_value(prev["effective_settings"].clone()).unwrap();
    let img_ok_raw = STANDARD.decode(&img_ok).unwrap();
    let planned =
        native_dispatch::plan_adapter(&latest, &[(300, 420, img_ok_raw.len())], &[0], 1, &eff)
            .unwrap();
    assert_eq!(planned.cut_after, vec![true]);
    native_dispatch::print_adapter(&latest, &[&img_ok_raw], &[0], 1, &eff, false)
        .await
        .unwrap();

    let wire = sim.recorded_prints.lock().unwrap().clone();
    let esc_z = find_esc_i_z(&wire);
    assert_eq!(esc_z[4], 0x0B);
    assert_eq!(esc_z[5], 40);
    assert_eq!(esc_z[6], 30);
    assert_eq!(u32::from_le_bytes(esc_z[7..11].try_into().unwrap()), 300);
    assert_eq!(find_esc_i_d(&wire), 0);

    // 2. Queued worker execution re-probes before sending: if SNMP is unreachable on TCP-only
    //    fallback so the live chip cannot be re-verified, worker fails closed pre-start (0 bytes).
    sim.recorded_prints.lock().unwrap().clear();
    let (st, created_job) = call(
        &router,
        tok,
        AxumMethod::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "unknown-chip-lan-no-snmp",
            &img_ok,
            1,
            "ql2-unknown-chip-lan-1",
            &prev,
        )),
    )
    .await;
    assert_eq!(st, AxumStatus::CREATED, "{created_job}");
    let jid = created_job["job"]["id"].as_str().unwrap();
    run_one_job(&state).await;

    let job = state.store.job(jid).unwrap().unwrap();
    assert_eq!(job.status, "failed", "{job:?}");
    assert_eq!(confirmed_pages(&job), Some(0));
    assert!(sim.recorded_prints.lock().unwrap().is_empty());
}

#[tokio::test]
async fn local_agent_usb_unknown_chip_dispatches_exact_payload_and_rejects_corrupt_chip() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql2-unknown-chip-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "ql2-unknown-chip-host")
        .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(
                "04f9-2228-sn-2110UNK",
                Some(0x2228), // QL-2110
                Some(models::ADAPTER_BROTHER_QL2),
                Some("QL-2110"),
                IdentificationConfidence::Confirmed,
                false,
            )],
        }),
    )
    .await;

    // 1. Answer automatic initial DeviceProbe with unknown 48x35 mm die-cut status + valid 159B DC1
    //    chip -> runs real worker::brother_ql2_observation.
    let chip = build_unknown_chip(
        980,
        "48x35 Unknown USB Label",
        (1, 0),
        (48, 35),
        [0, 12, 18, 530, 536, 560],
        [0, 20, 35, 385, 400, 415],
    );
    let dc1 = brother_ql2::encode_dc1_response(&chip).unwrap();
    let raw_status = raw_status_32b(QL_2110.model_code, 0x4B, 48, 35, true);

    let init_env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(init_req) = init_env.payload else {
        panic!("expected initial DeviceProbe, got {:?}", init_env.payload);
    };
    send_env(
        &mut ws,
        init_env.req_id,
        ok_ql2_probe_result(
            init_req.device_key,
            &raw_status,
            Some(&dc1),
            "QL-2110",
            QL_2110.model_code,
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printers()
            .unwrap()
            .iter()
            .any(|p| p.config.model == "QL-2110" && p.status == "ready")
    })
    .await;
    let printer = srv
        .state
        .store
        .printers()
        .unwrap()
        .into_iter()
        .find(|p| p.config.model == "QL-2110")
        .unwrap();
    let probe_path = format!("/api/printers/{}/probe", printer.id);
    assert_eq!(printer.capabilities["native_print_allowed"], true);
    assert_eq!(printer.capabilities["loaded_media"]["chip_supported"], true);

    // 2. Preview + submit job matching exact chip geometry (350 x 512).
    let png_b64_str = test_png_b64(350, 512);
    let png_raw = STANDARD.decode(&png_b64_str).unwrap();
    let (jid, preview) = submit_native_job_with_settings(
        &srv,
        &printer.id,
        std::slice::from_ref(&png_b64_str),
        1,
        json!({"mode": "standard", "cut_mode": "each_label"}),
        "ql2-unknown-usb-1",
    )
    .await;

    let dispatch = recv_ql2_dispatch_answering_probes(
        &mut ws,
        &raw_status,
        Some(&dc1),
        "QL-2110",
        QL_2110.model_code,
    )
    .await;
    assert_eq!(dispatch.job_id, jid);
    match &dispatch.expected_media {
        Some(ExpectedMedia::BrotherQl2(exp)) => {
            assert_eq!(exp.media_type, 0x4B);
            assert_eq!(exp.media_width_code, 48);
            assert_eq!(exp.media_length_code, 35);
            assert!(exp.require_mode9);
            assert!(!exp.require_two_color);
        }
        other => panic!("expected BrotherQl2 expected_media, got {other:?}"),
    }

    let blob = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
    let latest = srv.state.store.printer(&printer.id).unwrap().unwrap();
    let eff: PrintSettings = serde_json::from_value(preview["effective_settings"].clone()).unwrap();
    let (dyn_media, mut opts) = print_profiles::ql2_options(&eff, &latest).unwrap();
    assert!(dyn_media.is_dynamic_chip());
    opts.compression = Ql2Compression::Mode9;
    opts.auto_status_notify = true;
    opts.copies = 1;
    let expected = brother_ql2::encode_job(&QL_2110, &[&png_raw], &dyn_media, &opts).unwrap();
    assert_eq!(blob, expected.pages[0]);

    // 3. Completing job with matching 32B status preserves media_chip and keeps device ready.
    send_result(
        &mut ws,
        &dispatch.job_id,
        &dispatch.device_key,
        JobOutcome::Completed,
        false,
        1,
        Some(1),
        1,
        None,
        None,
        Some(&raw_status),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&jid).unwrap().unwrap().status == "completed" })
        .await;

    let after = srv.state.store.printer(&printer.id).unwrap().unwrap();
    assert_eq!(after.status, "ready");
    assert_eq!(after.capabilities["media_chip"]["paper_size_id"], 980);
    assert_eq!(after.capabilities["loaded_media"]["chip_supported"], true);

    // High-res mode scales die-cut length x2 cleanly on QL-2110 with unknown chip.
    let (_, hr_prof) = print_profiles::resolve(
        &after,
        PrintSettings {
            mode: PrintMode::HighResolution,
            cut_mode: CutMode::EachLabel,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hr_prof.min_length_dots, 700);
    assert_eq!(hr_prof.max_length_dots, 700);
    assert_eq!(hr_prof.printable_height_points, 512);

    // 4. Re-probing with a contradictory DC1 chip (status says 48x35, chip says 52x35) stops the
    //    device and blocks preview/dispatch without falling back to 62 mm.
    let mut bad_chip = chip;
    bad_chip.tape_width_mm = 52;
    let bad_dc1 = brother_ql2::encode_dc1_response(&bad_chip).unwrap();
    let (bad_probe, _) = tokio::join!(srv.admin(ReqMethod::POST, &probe_path, None), async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            ok_ql2_probe_result(
                "04f9-2228-sn-2110UNK",
                &raw_status,
                Some(&bad_dc1),
                "QL-2110",
                QL_2110.model_code,
            ),
        )
        .await;
    });
    assert_eq!(bad_probe.0, ReqStatus::OK, "{}", bad_probe.1);
    let stopped = srv.state.store.printer(&printer.id).unwrap().unwrap();
    assert_eq!(stopped.status, "stopped");
    assert_eq!(stopped.capabilities["native_print_allowed"], false);
    assert!(print_profiles::ql2_options(&PrintSettings::default(), &stopped).is_err());
}
