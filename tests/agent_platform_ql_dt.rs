//! Platform-side agent integration test for legacy Brother QL (`ql-g`) direct-thermal rolls
//! (`0x8A` continuous `dt90`/`dt102` and `0x8B` die-cut `dt102x51`/`dt102x152` on `QL-1115NWB`).

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/usb_family_helpers.rs"]
mod helpers;

use harness::{
    AgentTestServer, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use helpers::{
    download_and_verify_payload, probe_usb_via_api, send_progress, send_result,
    submit_native_job_with_settings, usb_device,
};
use label_printer_platform::models;
use lp_agent_proto::{
    AgentInventory, BrotherQlMediaKind, ExpectedMedia, IdentificationConfidence, JobOutcome,
    JobPhase, MessageBody, RawStatusFormat, TransportPlan, parse_brother_status,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

fn ql1115_frame(media_type: u8, width: u8, length: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x34, 0x45, 0x30]);
    f[10] = width;
    f[11] = media_type;
    f[17] = length;
    f
}

#[tokio::test]
async fn ql_1115nwb_dt_rolls_probe_dispatch_and_complete_through_agent() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql-dt-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "ql-dt-host").await;

    let key = "04f9-20ab-sn-QL1115DT";
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(
                key,
                Some(0x20AB),
                Some(models::ADAPTER_BROTHER_QL),
                Some("QL-1115NWB"),
                IdentificationConfidence::Confirmed,
                false,
            )],
        }),
    )
    .await;

    let initial_raw = ql1115_frame(0x8A, 90, 0);
    let env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(req) = env.payload else {
        panic!("expected initial DeviceProbe, got {:?}", env.payload);
    };
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            req.device_key,
            &initial_raw,
            RawStatusFormat::Brother32b,
            "QL-1115NWB",
            Some((0x34, 0x45)),
        ),
    )
    .await;

    wait_until(|| async {
        srv.state
            .store
            .printers()
            .unwrap()
            .iter()
            .any(|p| p.config.model == "QL-1115NWB" && p.status == "ready")
    })
    .await;
    let printer = srv.state.store.printers().unwrap().remove(0);

    // Exercise both continuous (dt90 0x8A, dt102 0x8A) and die-cut (dt102x51 0x8B, dt102x152 0x8B)
    // rolls end-to-end across probe -> capabilities -> native dispatch -> agent completion.
    for (
        matched_code,
        media_type,
        width,
        length,
        expected_kind,
        dk_counterpart_mt,
        png_w,
        png_h,
        expected_margin_dots,
    ) in [
        (
            "dt90",
            0x8Au8,
            90u8,
            0u8,
            BrotherQlMediaKind::DtContinuous,
            0x0Au8,
            400u32,
            1_026u32,
            None,
        ),
        (
            "dt102",
            0x8A,
            102,
            0,
            BrotherQlMediaKind::DtContinuous,
            0x0A,
            400,
            1_164,
            None,
        ),
        (
            "dt102x51",
            0x8B,
            102,
            51,
            BrotherQlMediaKind::DtDieCut,
            0x0B,
            526,
            1_164,
            Some(36u16),
        ),
        (
            "dt102x152",
            0x8B,
            102,
            152,
            BrotherQlMediaKind::DtDieCut,
            0x0B,
            1_660,
            1_164,
            Some(72u16),
        ),
    ] {
        let raw = ql1115_frame(media_type, width, length);
        let (pc, pbody) = probe_usb_via_api(
            &srv,
            &mut ws,
            &printer.id,
            models::ADAPTER_BROTHER_QL,
            &raw,
            RawStatusFormat::Brother32b,
            "QL-1115NWB",
            Some((0x34, 0x45)),
        )
        .await;
        assert_eq!(pc, StatusCode::OK, "case={matched_code}: {pbody}");
        assert_eq!(pbody["status"], "ready", "case={matched_code}: {pbody}");
        assert_eq!(
            pbody["capabilities"]["loaded_media"]["matched_code"], matched_code,
            "case={matched_code}: {pbody}"
        );

        // Verify platform print-capabilities reflect the loaded DT medium (including fixed die-cut margins).
        let (cc, cbody) = srv
            .admin(
                Method::GET,
                format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        assert_eq!(cc, StatusCode::OK, "case={matched_code}: {cbody}");
        assert_eq!(cbody["default_settings"]["media_code"], matched_code);
        if let Some(margin_dots) = expected_margin_dots {
            assert_eq!(cbody["modes"][0]["margin_dots"], margin_dots);
        }

        let png_b64 = test_png_b64(png_w, png_h);
        let (job_id, _preview) = submit_native_job_with_settings(
            &srv,
            &printer.id,
            &[png_b64],
            1,
            json!({
                "mode": "standard",
                "cut_mode": "each_label",
                "media_code": matched_code,
            }),
            &format!("agent-ql-{matched_code}"),
        )
        .await;

        let dispatch = recv_dispatch_answering_probes(
            &mut ws,
            &raw,
            RawStatusFormat::Brother32b,
            "QL-1115NWB",
            Some((0x34, 0x45)),
        )
        .await;
        assert_eq!(dispatch.job_id, job_id);
        let ExpectedMedia::BrotherQl(ref expected) = dispatch.expected_media.clone().unwrap()
        else {
            panic!("expected BrotherQl expected_media");
        };
        assert_eq!(expected.series_code, 0x34);
        assert_eq!(expected.model_code, 0x45);
        assert_eq!(expected.media_type, media_type);
        assert_eq!(expected.media_width_code, width);
        assert_eq!(expected.media_length_code, length);

        let payload = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
        let TransportPlan::BrotherQlUsb(ref plan) = dispatch.transport_plan else {
            panic!("expected BrotherQlUsb plan");
        };
        let page0 = &payload[plan.pages[0].offset..plan.pages[0].offset + plan.pages[0].len];
        // Verify platform encoder emitted `ESC i z <valid> <media_type> <width> <length>`.
        let esc_iz = page0
            .windows(7)
            .find(|w| w[0..3] == [0x1B, 0x69, 0x7A])
            .expect("ESC i z header present");
        assert_eq!(esc_iz[4], media_type, "case={matched_code}");
        assert_eq!(esc_iz[5], width, "case={matched_code}");
        assert_eq!(esc_iz[6], length, "case={matched_code}");
        if let Some(margin_dots) = expected_margin_dots {
            let [lo, hi] = margin_dots.to_le_bytes();
            assert!(
                page0.windows(5).any(|w| w == [0x1B, 0x69, 0x64, lo, hi]),
                "case={matched_code}: expected fixed margin ESC i d {margin_dots} dots"
            );
        }

        // Verify agent-proto precheck accepts live DT frame and rejects same-size DK counterpart.
        let parsed = parse_brother_status(&raw).unwrap();
        assert_eq!(parsed.ql_media_kind(), Some(expected_kind));
        assert!(parsed.matches_expected_ql_media(expected));
        let dk_parsed =
            parse_brother_status(&ql1115_frame(dk_counterpart_mt, width, length)).unwrap();
        assert!(!dk_parsed.matches_expected_ql_roll(expected));
        assert!(!parsed.same_ql_media(&dk_parsed));

        send_progress(
            &mut ws,
            &dispatch.job_id,
            &dispatch.device_key,
            JobPhase::PreCheckPassed,
            0,
            0,
            1,
        )
        .await;
        send_progress(
            &mut ws,
            &dispatch.job_id,
            &dispatch.device_key,
            JobPhase::WritingStarted,
            0,
            1,
            1,
        )
        .await;
        send_progress(
            &mut ws,
            &dispatch.job_id,
            &dispatch.device_key,
            JobPhase::PageConfirmed,
            1,
            1,
            1,
        )
        .await;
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
            Some(&raw),
        )
        .await;

        wait_until(|| async {
            srv.state
                .store
                .job(&job_id)
                .unwrap()
                .is_some_and(|j| j.status == "completed")
        })
        .await;
    }
}
