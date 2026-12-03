//! Platform-side local-agent USB integration tests for Brother next-generation QL2
//! (`brother_ql2`: `QL-2110` / `QL-2140NW` / `QL-2150NWB`) 62 mm black/red two-color printing:
//! automatic detection via byte 25 (`0x81`) and DC1 media chip, exact wire parity with LAN (TIFF
//! PackBits forced even when Mode 9 is advertised), `expected_color_mode_code` freezing, and
//! post-job DC1 `media_chip` preservation / roll-empty invalidation.

#[path = "color_models_sim/mod.rs"]
#[allow(dead_code)]
mod color_sim;
#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/usb_family_helpers.rs"]
mod helpers;

use base64::{Engine, engine::general_purpose::STANDARD};
use color_sim::rich_bicolor_test_png_b64;
use harness::{AgentTestServer, WsClient, recv_env, send_env, test_png_b64, wait_until};
use helpers::{
    download_and_verify_payload, send_result, submit_native_job_with_settings, usb_device,
};
use label_printer_platform::{
    models, print_profiles,
    print_settings::PrintSettings,
    protocol::brother_ql2::{self, QL2_SERIES_CODE, Ql2Compression, Ql2MediaChipV1, V1_BINARY_LEN},
};
use lp_agent_proto::{
    AgentInventory, DeviceProbeResult, ErrorCode, ExpectedMedia, IdentificationConfidence,
    JobDispatch, JobOutcome, MessageBody, RawStatusFormat,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

fn ql2_status_32b(
    ql2: &brother_ql2::Ql2Model,
    media_type: u8,
    width_code: u8,
    length_code: u8,
    mode_flags: u8,
    color_mode_code: u8,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, QL2_SERIES_CODE, ql2.model_code, 0x30]);
    f[10] = width_code;
    f[11] = media_type;
    f[15] = mode_flags;
    f[16] = 0x5F; // 80.0% remaining
    f[17] = length_code;
    f[23] = 0x00;
    f[25] = color_mode_code;
    f
}

fn ql2_chip_dc1(name_mm: &str, width_mm: u8, length_mm: u8, color_type_byte: u8) -> Vec<u8> {
    let mut bin = [0u8; V1_BINARY_LEN];
    bin[0x00..0x02].copy_from_slice(&258_u16.to_le_bytes());
    bin[0x02..0x02 + name_mm.len()].copy_from_slice(name_mm.as_bytes());
    bin[0x46..0x48].copy_from_slice(&15_240_u16.to_le_bytes());
    bin[0x49] = 1; // Standard shape
    bin[0x4C..0x4E].copy_from_slice(&720_u16.to_le_bytes());
    bin[0x4E] = color_type_byte; // 0 = Monochrome, 1 = BiColor
    bin[0x4F..0x52].copy_from_slice(&[0x00, 0x00, 0x00]);
    if color_type_byte == 1 {
        bin[0x52..0x55].copy_from_slice(&[0xD6, 0x28, 0x28]);
    }
    bin[0x55..0x58].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    bin[0x66..0x68].copy_from_slice(&12_i16.to_le_bytes());
    bin[0x6C..0x6E].copy_from_slice(&709_i16.to_le_bytes());
    bin[0x8A] = 1;
    bin[0x8B] = width_mm;
    bin[0x8C] = length_mm;
    let chip = Ql2MediaChipV1::from_bytes(&bin).unwrap();
    brother_ql2::encode_dc1_response(&chip).unwrap().to_vec()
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

#[tokio::test]
async fn ql2_agent_usb_bicolor_wire_parity_with_lan_and_chip_preservation() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql2-bicolor-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "ql2-bicolor-host")
        .await;

    let ql2110 = &brother_ql2::QL_2110;
    let ql2150 = &brother_ql2::QL_2150NWB;

    let raw2110_bi = ql2_status_32b(ql2110, 0x4A, 62, 0, 0x01, 0x81);
    let chip_bi = ql2_chip_dc1("DK-22251 62mm", 62, 0, 1); // BiColor
    let chip_mono = ql2_chip_dc1("DK-22205 62mm", 62, 0, 0); // Monochrome
    let raw2150_unspec = ql2_status_32b(ql2150, 0x4A, 62, 0, 0x01, 0x00);

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(
                    "04f9-2228-sn-2110BI",
                    Some(0x2228),
                    Some(models::ADAPTER_BROTHER_QL2),
                    Some("QL-2110"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
                usb_device(
                    "04f9-222a-sn-2150BI",
                    Some(0x222A),
                    Some(models::ADAPTER_BROTHER_QL2),
                    Some("QL-2150NWB"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
            ],
        }),
    )
    .await;

    for _ in 0..2 {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe, got {:?}", env.payload);
        };
        let reply = match req.device_key.as_str() {
            "04f9-2228-sn-2110BI" => {
                ok_ql2_probe_result(req.device_key, &raw2110_bi, Some(&chip_bi), "QL-2110", 0x33)
            }
            "04f9-222a-sn-2150BI" => ok_ql2_probe_result(
                req.device_key,
                &raw2150_unspec,
                Some(&chip_bi),
                "QL-2150NWB",
                0x35,
            ),
            other => panic!("unexpected probe key {other}"),
        };
        send_env(&mut ws, env.req_id, reply).await;
    }
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 2 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let p2110 = printers
        .iter()
        .find(|p| p.config.model == "QL-2110")
        .unwrap()
        .clone();
    let p2150 = printers
        .iter()
        .find(|p| p.config.model == "QL-2150NWB")
        .unwrap()
        .clone();

    // 1. Both QL-2110 (0x81 + BiColor chip) and QL-2150NWB (0x00 + BiColor chip) auto-detect
    // bicolor_black_red without manual roll-kind confirmation.
    let (sc, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(sc, StatusCode::OK);
    for p in [&p2110, &p2150] {
        let row = plist
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == p.id)
            .unwrap();
        assert_eq!(row["color_capability"], "bicolor_black_red");
        assert!(row["roll_media_confirmable"].is_null());
    }
    let (rk_st, _) = srv
        .admin(
            Method::PUT,
            format!("/api/printers/{}/roll-kind", p2110.id),
            Some(json!({ "roll_media_kind": "dk_2251_bicolor" })),
        )
        .await;
    assert_eq!(rk_st, StatusCode::BAD_REQUEST);

    let png_b64 = rich_bicolor_test_png_b64(240, 697);
    let png_raw = STANDARD.decode(&png_b64).unwrap();

    // 2. QL-2110 (0x81, Mode 9 advertised): two-color forces TIFF PackBits (require_mode9 = false)
    // and matches brother_ql2::encode_job byte-for-byte.
    let (jid2110, pv2110) = submit_native_job_with_settings(
        &srv,
        &p2110.id,
        std::slice::from_ref(&png_b64),
        1,
        json!({ "mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": true, "mirror": true }),
        "ql2110-bi-1",
    )
    .await;
    let d2110 = recv_ql2_dispatch_answering_probes(
        &mut ws,
        &raw2110_bi,
        Some(&chip_bi),
        "QL-2110",
        ql2110.model_code,
    )
    .await;
    assert_eq!(d2110.job_id, jid2110);
    match &d2110.expected_media {
        Some(ExpectedMedia::BrotherQl2(exp)) => {
            assert!(exp.require_two_color);
            assert!(!exp.require_mode9, "two-color must force TIFF, not Mode 9");
            assert_eq!(exp.expected_color_mode_code, Some(0x81));
        }
        other => panic!("expected BrotherQl2 expected_media, got {other:?}"),
    }
    let blob2110 = download_and_verify_payload(&srv, &enrolled.agent_token, &d2110).await;
    let p2110_latest = srv.state.store.printer(&p2110.id).unwrap().unwrap();
    let eff2110: PrintSettings =
        serde_json::from_value(pv2110["effective_settings"].clone()).unwrap();
    let (media62, mut opts2110) = print_profiles::ql2_options(&eff2110, &p2110_latest).unwrap();
    opts2110.compression = Ql2Compression::Tiff;
    opts2110.auto_status_notify = true;
    opts2110.copies = 1;
    let expected2110 = brother_ql2::encode_job(ql2110, &[&png_raw], &media62, &opts2110).unwrap();
    assert_eq!(blob2110, expected2110.pages[0]);
    assert!(blob2110.windows(2).any(|w| w == [0x4D, 0x02]));
    assert!(blob2110.windows(4).any(|w| w == [0x1B, 0x69, 0x21, 0x00]));
    send_result(
        &mut ws,
        &d2110.job_id,
        &d2110.device_key,
        JobOutcome::Completed,
        false,
        1,
        Some(1),
        1,
        None,
        None,
        Some(&raw2110_bi),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&jid2110).unwrap().unwrap().status == "completed" })
        .await;

    // 3. QL-2150NWB with byte 25 = 0x00 + BiColor DC1 chip: post-job 32B status preserves
    // media_chip and color_capability = bicolor_black_red.
    let (jid2150, pv2150) = submit_native_job_with_settings(
        &srv,
        &p2150.id,
        std::slice::from_ref(&png_b64),
        1,
        json!({ "mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": false }),
        "ql2150-bi-chip",
    )
    .await;
    let d2150 = recv_ql2_dispatch_answering_probes(
        &mut ws,
        &raw2150_unspec,
        Some(&chip_bi),
        "QL-2150NWB",
        ql2150.model_code,
    )
    .await;
    assert_eq!(d2150.job_id, jid2150);
    match &d2150.expected_media {
        Some(ExpectedMedia::BrotherQl2(exp)) => {
            assert!(exp.require_two_color);
            assert!(!exp.require_mode9);
            assert_eq!(exp.expected_color_mode_code, Some(0x00));
        }
        other => panic!("expected BrotherQl2 expected_media, got {other:?}"),
    }
    let blob2150 = download_and_verify_payload(&srv, &enrolled.agent_token, &d2150).await;
    let p2150_latest = srv.state.store.printer(&p2150.id).unwrap().unwrap();
    let eff2150: PrintSettings =
        serde_json::from_value(pv2150["effective_settings"].clone()).unwrap();
    let (media62_2150, mut opts2150) =
        print_profiles::ql2_options(&eff2150, &p2150_latest).unwrap();
    opts2150.compression = Ql2Compression::Tiff;
    opts2150.auto_status_notify = true;
    opts2150.copies = 1;
    let expected2150 =
        brother_ql2::encode_job(ql2150, &[&png_raw], &media62_2150, &opts2150).unwrap();
    assert_eq!(blob2150, expected2150.pages[0]);

    send_result(
        &mut ws,
        &d2150.job_id,
        &d2150.device_key,
        JobOutcome::Completed,
        false,
        1,
        Some(1),
        1,
        None,
        None,
        Some(&raw2150_unspec),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&jid2150).unwrap().unwrap().status == "completed" })
        .await;

    let (sc, plist_after) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(sc, StatusCode::OK);
    let row2150 = plist_after
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == p2150.id)
        .unwrap();
    assert_eq!(row2150["color_capability"], "bicolor_black_red");
    assert_eq!(
        row2150["capabilities"]["media_chip"]["color_structure"],
        "bi_color"
    );
    assert_eq!(
        row2150["capabilities"]["loaded_media"]["two_color_detected"],
        true
    );

    // 4. QL-2150NWB with byte 25 = 0x81 contradicted by Monochrome DC1 chip stays monochrome_1bit
    // across a completed monochrome job and rejects two_color=true.
    let raw2150_81 = ql2_status_32b(ql2150, 0x4A, 62, 0, 0x01, 0x81);
    let probe_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", p2150.id),
        None,
    );
    let probe_ws = async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            ok_ql2_probe_result(
                "04f9-222a-sn-2150BI",
                &raw2150_81,
                Some(&chip_mono),
                "QL-2150NWB",
                ql2150.model_code,
            ),
        )
        .await;
    };
    let ((ps, pbody), ()) = tokio::join!(probe_http, probe_ws);
    assert_eq!(ps, StatusCode::OK, "{pbody}");
    let (sc, plist_mono) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(sc, StatusCode::OK);
    let row2150_mono = plist_mono
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == p2150.id)
        .unwrap();
    assert_eq!(row2150_mono["color_capability"], "monochrome_1bit");

    let (st, err) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p2150.id,
                "pages_base64": [&png_b64],
                "copies": 1,
                "settings": { "mode": "standard", "cut_mode": "each_label", "two_color": true },
            })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    assert!(
        err["error"]
            .as_str()
            .unwrap_or("")
            .contains("未装载 62 mm 黑红卷")
    );

    let mono_png_b64 = test_png_b64(240, 697);
    let (jid_mono, _) = submit_native_job_with_settings(
        &srv,
        &p2150.id,
        std::slice::from_ref(&mono_png_b64),
        1,
        json!({ "mode": "standard", "cut_mode": "each_label" }),
        "ql2150-mono-chip-keep",
    )
    .await;
    let d_mono = recv_ql2_dispatch_answering_probes(
        &mut ws,
        &raw2150_81,
        Some(&chip_mono),
        "QL-2150NWB",
        ql2150.model_code,
    )
    .await;
    assert_eq!(d_mono.job_id, jid_mono);
    send_result(
        &mut ws,
        &d_mono.job_id,
        &d_mono.device_key,
        JobOutcome::Completed,
        false,
        1,
        Some(1),
        1,
        None,
        None,
        Some(&raw2150_81),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&jid_mono).unwrap().unwrap().status == "completed" })
        .await;
    let after_mono = srv.state.store.printer(&p2150.id).unwrap().unwrap();
    assert_eq!(
        after_mono.capabilities["media_chip"]["color_structure"],
        "monochrome"
    );
    assert_eq!(
        after_mono.capabilities["loaded_media"]["two_color_detected"],
        false
    );

    // 5. Empty roll in post-job final_raw_status_b64 drops stale media_chip immediately.
    let raw2150_empty = ql2_status_32b(ql2150, 0x00, 0, 0, 0x01, 0x00);
    let (jid_empty, _) = submit_native_job_with_settings(
        &srv,
        &p2150.id,
        std::slice::from_ref(&mono_png_b64),
        1,
        json!({ "mode": "standard", "cut_mode": "each_label" }),
        "ql2150-drop-chip",
    )
    .await;
    let d_empty = recv_ql2_dispatch_answering_probes(
        &mut ws,
        &raw2150_81,
        Some(&chip_mono),
        "QL-2150NWB",
        ql2150.model_code,
    )
    .await;
    send_result(
        &mut ws,
        &d_empty.job_id,
        &d_empty.device_key,
        JobOutcome::Uncertain,
        false,
        0,
        Some(1),
        1,
        Some(ErrorCode::DeviceErrorState),
        Some("未装标签卷"),
        Some(&raw2150_empty),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&jid_empty).unwrap().unwrap().status == "needs_review"
    })
    .await;
    let after_empty = srv.state.store.printer(&p2150.id).unwrap().unwrap();
    assert!(after_empty.capabilities["media_chip"].is_null());
}
