//! Core loopback TCP 9100 transport tests for Brother VC-500W:
//! endpoint validation, fragmented probe, normal single/multi-label/multi-copy printing,
//! pre-encoded dispatch, cancellation, and per-device serialization.
use super::{
    config::parse_config_xml,
    encoding::{Vc500wImageInput, Vc500wPageInput, Vc500wPrintOptions, encode_job},
    geometry::Vc500wOrientation,
    net::{
        Vc500wCancelToken, Vc500wLinkTimeouts, print_encoded_job_at, print_job_at, probe_at,
        probe_config_at, probe_status_at, validate_endpoint,
    },
    net_sim::{
        FAST_TIMEOUTS, SimServer, SimState, config_body, framed_reply, status_body, tiny_9mm_rgb,
    },
    xml::{Vc500wCutMode, Vc500wPrintMode},
};
use crate::protocol::device_state::PrintFailure;
use std::{collections::VecDeque, sync::atomic::Ordering, time::Duration};
use tokio::time::timeout;

#[test]
fn endpoint_validation_requires_tcp_ip_and_port() {
    assert!(validate_endpoint("tcp://127.0.0.1:9100").is_ok());
    assert!(validate_endpoint("tcp://192.0.2.10:9100").is_ok());
    assert!(validate_endpoint("tcp://[::1]:9100").is_ok());
    for bad in [
        "http://192.0.2.10:9100",
        "tcp://printer.local:9100",
        "tcp://192.0.2.10",
        "tcp://192.0.2.10:0",
        "tcp://user@192.0.2.10:9100",
        "tcp://192.0.2.10:9100/config.xml",
        "tcp://192.0.2.10:9100?x=1",
    ] {
        assert!(validate_endpoint(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn probe_reads_config_and_status_over_fragmented_tcp() {
    let server = SimServer::start(SimState {
        default_config: framed_reply(&config_body("1"), 0x00),
        default_status: framed_reply(&status_body("IDLE", "READY FOR PRINT", "NONE"), b'\n'),
        fragment_byte_by_byte: true,
        ..SimState::default()
    })
    .await;

    let snap = probe_at(server.addr, FAST_TIMEOUTS).await.unwrap();
    assert_eq!(snap.config.crossweb_dpi, 320);
    assert_eq!(
        snap.summary.loaded_roll.part_number.as_deref(),
        Some("CZ-1004")
    );
    assert!(snap.summary.can_print);
    assert_eq!(server.total_connections.load(Ordering::SeqCst), 2);
    assert!(server.state.lock().unwrap().other_requests.is_empty());
    server.stop();
}

#[tokio::test]
async fn print_normal_single_label_full_and_half_cut_and_immediate_disconnect() {
    // 1. Full cut -> PREPARING PRINT -> PRINTING -> SUCCESS
    let server = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(
                &status_body("BUSY", "PREPARING PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(&status_body("BUSY", "PRINTING", "NONE"), 0x00)),
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)),
        ]),
        default_status: framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00),
        ..SimState::default()
    })
    .await;

    let rgb = tiny_9mm_rgb([12, 34, 56]);
    let page = [Vc500wPageInput::new(
        Vc500wImageInput::Rgb24 {
            width: 20,
            height: 10,
            pixels: &rgb,
        },
        Vc500wOrientation::Landscape,
    )];
    let outcome = print_job_at(
        server.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap();
    assert_eq!(outcome.total_pages, 1);
    assert_eq!(outcome.completed_pages, 1);
    {
        let st = server.state.lock().unwrap();
        assert_eq!(st.recorded_prints.len(), 1);
        let p = &st.recorded_prints[0];
        assert!(p.xml.contains("<mode>vivid</mode>"));
        assert!(p.xml.contains("<cutmode>full</cutmode>"));
        assert!(p.xml.contains("<dataformat>rawrgb</dataformat>"));
        assert_eq!(p.rgb.len(), 132 * 237 * 3);
        assert_eq!(&p.rgb[..3], &[12, 34, 56]);
        assert!(p.client_closed_after_second_ack);
        assert!(st.other_requests.is_empty());
    }
    server.stop();

    // 2. Half cut via pre-encoded job -> PRINTING -> READY_FOR_CUT completes cleanly.
    let cfg = parse_config_xml(config_body("3/8").as_bytes()).unwrap();
    let half_opts = Vc500wPrintOptions {
        mode: Vc500wPrintMode::Standard,
        cut_mode: Vc500wCutMode::Half,
        ..Vc500wPrintOptions::default()
    };
    let encoded = encode_job(&cfg, &page, &half_opts).unwrap();
    let server2 = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)),
            Some(framed_reply(&status_body("BUSY", "PRINTING", "NONE"), 0x00)),
            Some(framed_reply(
                &status_body("IDLE", "READY_FOR_CUT", "NONE"),
                0x00,
            )),
        ]),
        default_status: framed_reply(&status_body("IDLE", "READY_FOR_CUT", "NONE"), 0x00),
        ..SimState::default()
    })
    .await;

    let outcome2 = print_encoded_job_at(server2.addr, &encoded, Some(&cfg), FAST_TIMEOUTS, None)
        .await
        .unwrap();
    assert_eq!(outcome2.completed_pages, 1);
    {
        let st = server2.state.lock().unwrap();
        assert!(st.recorded_prints[0].xml.contains("<mode>color</mode>"));
        assert!(
            st.recorded_prints[0]
                .xml
                .contains("<cutmode>half</cutmode>")
        );
    }
    server2.stop();
}

#[tokio::test]
async fn print_multi_label_multi_copy_uses_collated_order_and_non_last_half_cut() {
    let mut statuses = VecDeque::new();
    statuses.push_back(Some(framed_reply(
        &status_body("IDLE", "READY FOR PRINT", "NONE"),
        0x00,
    )));
    for label_idx in 0..4 {
        if label_idx > 0 {
            statuses.push_back(Some(framed_reply(
                &status_body("IDLE", "SUCCESS", "NONE"),
                0x00,
            )));
        }
        statuses.push_back(Some(framed_reply(
            &status_body("BUSY", "PRINTING", "NONE"),
            0x00,
        )));
        statuses.push_back(Some(framed_reply(
            &status_body("IDLE", "SUCCESS", "NONE"),
            0x00,
        )));
    }
    let server = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: statuses,
        default_status: framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00),
        ..SimState::default()
    })
    .await;

    let rgb_a = tiny_9mm_rgb([200, 10, 10]);
    let rgb_b = tiny_9mm_rgb([10, 10, 200]);
    let pages = [
        Vc500wPageInput::new(
            Vc500wImageInput::Rgb24 {
                width: 20,
                height: 10,
                pixels: &rgb_a,
            },
            Vc500wOrientation::Landscape,
        ),
        Vc500wPageInput::new(
            Vc500wImageInput::Rgb24 {
                width: 20,
                height: 10,
                pixels: &rgb_b,
            },
            Vc500wOrientation::Landscape,
        ),
    ];
    let opts = Vc500wPrintOptions {
        cut_mode: Vc500wCutMode::Full,
        copies: 2,
        ..Vc500wPrintOptions::default()
    };
    let outcome = print_job_at(server.addr, &pages, &opts, FAST_TIMEOUTS, None)
        .await
        .unwrap();
    assert_eq!(outcome.total_pages, 4);
    assert_eq!(outcome.completed_pages, 4);

    {
        let st = server.state.lock().unwrap();
        assert_eq!(st.recorded_prints.len(), 4);
        let expected = [
            ("<cutmode>half</cutmode>", [200_u8, 10, 10]),
            ("<cutmode>half</cutmode>", [10, 10, 200]),
            ("<cutmode>half</cutmode>", [200, 10, 10]),
            ("<cutmode>full</cutmode>", [10, 10, 200]),
        ];
        for (idx, (cut_tag, pixel)) in expected.into_iter().enumerate() {
            assert!(st.recorded_prints[idx].xml.contains(cut_tag), "label {idx}");
            assert_eq!(&st.recorded_prints[idx].rgb[..3], &pixel, "label {idx}");
        }
    }
    server.stop();
}

#[tokio::test]
async fn cancellation_aborts_promptly_without_wire_cancel_commands() {
    let rgb = tiny_9mm_rgb([42, 42, 42]);
    let page = [Vc500wPageInput::new(
        Vc500wImageInput::Rgb24 {
            width: 20,
            height: 10,
            pixels: &rgb,
        },
        Vc500wOrientation::Landscape,
    )];

    // 1. Pre-cancelled token opens zero TCP connections.
    let pre_server = SimServer::start(SimState::default()).await;
    let pre_token = Vc500wCancelToken::new();
    pre_token.cancel();
    let pre_err = print_job_at(
        pre_server.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        Some(&pre_token),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&pre_err),
        Some(PrintFailure::PreStart { .. })
    ));
    assert_eq!(pre_server.total_connections.load(Ordering::SeqCst), 0);
    pre_server.stop();

    // 2. Cancel triggered during label 1 polling of a 2-copy job -> prompt exit, label 2 never
    //    sent, zero non-protocol/cancel bytes transmitted.
    let mid_token = Vc500wCancelToken::new();
    let mid_server = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(&status_body("BUSY", "PRINTING", "NONE"), 0x00)),
        ]),
        default_status: framed_reply(&status_body("BUSY", "PRINTING", "NONE"), 0x00),
        notify_on_status_call: Some((2, mid_token.clone())),
        ..SimState::default()
    })
    .await;

    let slow_poll = Vc500wLinkTimeouts {
        completion_poll: Duration::from_secs(30),
        completion_timeout: Duration::from_secs(60),
        ..FAST_TIMEOUTS
    };
    let err = timeout(
        Duration::from_secs(10),
        print_job_at(
            mid_server.addr,
            &page,
            &Vc500wPrintOptions {
                copies: 2,
                ..Vc500wPrintOptions::default()
            },
            slow_poll,
            Some(&mid_token),
        ),
    )
    .await
    .expect("cancellation must wake completion_poll sleep instead of waiting 30 s")
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            total_pages: 2,
            transmitted_pages: Some(1),
            ..
        })
    ));
    {
        let st = mid_server.state.lock().unwrap();
        assert_eq!(st.status_calls, 2);
        assert_eq!(st.recorded_prints.len(), 1);
        assert!(st.other_requests.is_empty());
    }
    mid_server.stop();
}

#[tokio::test]
async fn per_device_lock_serializes_concurrent_operations() {
    let server = SimServer::start(SimState {
        default_config: framed_reply(&config_body("2"), 0x00),
        default_status: framed_reply(&status_body("IDLE", "READY FOR PRINT", "NONE"), 0x00),
        hold_connection: Duration::from_millis(35),
        ..SimState::default()
    })
    .await;

    let (r1, r2, r3) = tokio::join!(
        probe_config_at(server.addr, FAST_TIMEOUTS),
        probe_status_at(server.addr, FAST_TIMEOUTS),
        probe_config_at(server.addr, FAST_TIMEOUTS),
    );
    assert!(r1.is_ok());
    assert!(r2.is_ok());
    assert!(r3.is_ok());
    assert_eq!(server.max_concurrent.load(Ordering::SeqCst), 1);
    assert_eq!(server.total_connections.load(Ordering::SeqCst), 3);
    server.stop();
}
