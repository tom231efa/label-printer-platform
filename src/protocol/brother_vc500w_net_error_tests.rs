//! Error, timeout, stale-`SUCCESS`, recovery, and safety-tightening loopback simulator tests for
//! the Brother VC-500W network transport.
use super::{
    encoding::{Vc500wImageInput, Vc500wPageInput, Vc500wPrintOptions},
    geometry::Vc500wOrientation,
    net::print_job_at,
    net_sim::{
        FAST_TIMEOUTS, PrintAction, SimServer, SimState, config_body, framed_reply, status_body,
        tiny_9mm_rgb,
    },
};
use crate::protocol::device_state::PrintFailure;
use std::collections::VecDeque;

#[tokio::test]
async fn completion_ignores_stale_success_and_times_out_if_never_active() {
    let rgb = tiny_9mm_rgb([1, 2, 3]);
    let page = [Vc500wPageInput::new(
        Vc500wImageInput::Rgb24 {
            width: 20,
            height: 10,
            pixels: &rgb,
        },
        Vc500wOrientation::Landscape,
    )];

    // A: two stale SUCCESS replies ignored until PREPARING PRINT -> SUCCESS arrives.
    let server = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)), // pre-flight
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)), // stale #1
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)), // stale #2
            Some(framed_reply(
                &status_body("BUSY", "PREPARING PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)), // real completion
        ]),
        default_status: framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00),
        ..SimState::default()
    })
    .await;
    let ok = print_job_at(
        server.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap();
    assert_eq!(ok.completed_pages, 1);
    assert_eq!(server.state.lock().unwrap().status_calls, 5);
    server.stop();

    // B: stuck on stale SUCCESS forever -> Uncertain timeout, never false completion.
    let stuck = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        default_status: framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00),
        ..SimState::default()
    })
    .await;
    let err = print_job_at(
        stuck.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            total_pages: 1,
            transmitted_pages: Some(1),
            ..
        })
    ));
    stuck.stop();
}

#[tokio::test]
async fn pre_start_blocking_busy_retry_exhaustion_and_per_err_no_media() {
    let rgb = tiny_9mm_rgb([5, 6, 7]);
    let page = [Vc500wPageInput::new(
        Vc500wImageInput::Rgb24 {
            width: 20,
            height: 10,
            pixels: &rgb,
        },
        Vc500wOrientation::Landscape,
    )];

    // 1. Pre-start ERROR + NO MEDIA -> PreStart with zero print commands sent.
    let no_media = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        default_status: framed_reply(&status_body("ERROR", "IDLE", "NO MEDIA"), 0x00),
        ..SimState::default()
    })
    .await;
    let err0 = print_job_at(
        no_media.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err0),
        Some(PrintFailure::PreStart { busy: false, .. })
    ));
    assert!(no_media.state.lock().unwrap().recorded_prints.is_empty());
    no_media.stop();

    // 2. 1st ACK Busy(1) retried twice then accepted -> succeeds cleanly.
    let busy_ok = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(&status_body("BUSY", "PRINTING", "NONE"), 0x00)),
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)),
        ]),
        default_status: framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00),
        print_actions: VecDeque::from([
            PrintAction::RejectFirstAck(1),
            PrintAction::RejectFirstAck(1),
            PrintAction::Accept {
                second_ack_code: 0,
                silent_second_ack: false,
            },
        ]),
        ..SimState::default()
    })
    .await;
    assert_eq!(
        print_job_at(
            busy_ok.addr,
            &page,
            &Vc500wPrintOptions::default(),
            FAST_TIMEOUTS,
            None,
        )
        .await
        .unwrap()
        .completed_pages,
        1
    );
    busy_ok.stop();

    // 3. 1st ACK Busy(1) exhausted -> PreStart { busy: true } with zero payloads written.
    let busy_fail = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        default_status: framed_reply(&status_body("IDLE", "READY FOR PRINT", "NONE"), 0x00),
        print_actions: VecDeque::from([
            PrintAction::RejectFirstAck(1),
            PrintAction::RejectFirstAck(1),
            PrintAction::RejectFirstAck(1),
        ]),
        ..SimState::default()
    })
    .await;
    let err_busy = print_job_at(
        busy_fail.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err_busy),
        Some(PrintFailure::PreStart { busy: true, .. })
    ));
    assert!(busy_fail.state.lock().unwrap().recorded_prints.is_empty());
    busy_fail.stop();

    // 4. 1st ACK PerErr(3) + empty cassette_type in /config.xml -> PreStart "未装标签卷".
    let per_err = SimServer::start(SimState {
        config_replies: VecDeque::from([
            Some(framed_reply(&config_body("3/8"), 0x00)),
            Some(framed_reply(&config_body(""), 0x00)),
        ]),
        default_config: framed_reply(&config_body(""), 0x00),
        default_status: framed_reply(&status_body("IDLE", "READY FOR PRINT", "NONE"), 0x00),
        print_actions: VecDeque::from([PrintAction::RejectFirstAck(3)]),
        ..SimState::default()
    })
    .await;
    let err = print_job_at(
        per_err.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    match PrintFailure::find(&err) {
        Some(PrintFailure::PreStart {
            message,
            busy: false,
            ..
        }) => assert_eq!(message, "未装标签卷"),
        other => panic!("expected PreStart NoMedia, got {other:?}"),
    }
    per_err.stop();
}

#[tokio::test]
async fn mid_print_recovery_fatal_door_open_and_no_auto_resend_safety() {
    let rgb = tiny_9mm_rgb([5, 6, 7]);
    let page = [Vc500wPageInput::new(
        Vc500wImageInput::Rgb24 {
            width: 20,
            height: 10,
            pixels: &rgb,
        },
        Vc500wOrientation::Landscape,
    )];

    // 1. Mid-print COOLDOWN recovers to PRINTING -> SUCCESS without resending payload.
    let cooldown = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(&status_body("BUSY", "COOLDOWN", "NONE"), 0x00)),
            Some(framed_reply(&status_body("BUSY", "COOLDOWN", "NONE"), 0x00)),
            Some(framed_reply(&status_body("BUSY", "PRINTING", "NONE"), 0x00)),
            Some(framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00)),
        ]),
        default_status: framed_reply(&status_body("IDLE", "SUCCESS", "NONE"), 0x00),
        ..SimState::default()
    })
    .await;
    assert_eq!(
        print_job_at(
            cooldown.addr,
            &page,
            &Vc500wPrintOptions::default(),
            FAST_TIMEOUTS,
            None,
        )
        .await
        .unwrap()
        .completed_pages,
        1
    );
    assert_eq!(cooldown.state.lock().unwrap().recorded_prints.len(), 1);
    cooldown.stop();

    // 2. Mid-print fatal DOOR OPEN aborts immediately and never sends label 2.
    let door_open = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(
                &status_body("ERROR", "PRINTING", "DOOR OPEN"),
                0x00,
            )),
        ]),
        default_status: framed_reply(&status_body("ERROR", "PRINTING", "DOOR OPEN"), 0x00),
        ..SimState::default()
    })
    .await;
    let two_copies = Vc500wPrintOptions {
        copies: 2,
        ..Vc500wPrintOptions::default()
    };
    let err = print_job_at(door_open.addr, &page, &two_copies, FAST_TIMEOUTS, None)
        .await
        .unwrap_err();
    match PrintFailure::find(&err) {
        Some(PrintFailure::Uncertain {
            message,
            confirmed_pages: 0,
            total_pages: 2,
            transmitted_pages: Some(1),
            ..
        }) => assert_eq!(message, "舱盖未关"),
        other => panic!("expected Uncertain DoorOpen, got {other:?}"),
    }
    assert_eq!(door_open.state.lock().unwrap().recorded_prints.len(), 1);
    door_open.stop();

    // 3. Post-send COOLDOWN recovering into READY FOR PRINT never auto-resends.
    let reset = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
            Some(framed_reply(&status_body("BUSY", "COOLDOWN", "NONE"), 0x00)),
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
        ]),
        default_status: framed_reply(&status_body("IDLE", "READY FOR PRINT", "NONE"), 0x00),
        ..SimState::default()
    })
    .await;
    let err_reset = print_job_at(
        reset.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err_reset),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            total_pages: 1,
            transmitted_pages: Some(1),
            ..
        })
    ));
    assert_eq!(reset.state.lock().unwrap().recorded_prints.len(), 1);
    reset.stop();
}

#[tokio::test]
async fn unresponsive_device_fails_cleanly_at_config_ack1_ack2_and_status() {
    let rgb = tiny_9mm_rgb([9, 9, 9]);
    let page = [Vc500wPageInput::new(
        Vc500wImageInput::Rgb24 {
            width: 20,
            height: 10,
            pixels: &rgb,
        },
        Vc500wOrientation::Landscape,
    )];

    // 1. Silent /config.xml -> PreStart
    let silent_cfg = SimServer::start(SimState {
        config_replies: VecDeque::from([None]),
        ..SimState::default()
    })
    .await;
    let err0 = print_job_at(
        silent_cfg.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err0),
        Some(PrintFailure::PreStart { .. })
    ));
    silent_cfg.stop();

    // 2. Silent 1st ACK -> PreStart (no pixels sent)
    let silent1 = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        default_status: framed_reply(&status_body("IDLE", "READY FOR PRINT", "NONE"), 0x00),
        print_actions: VecDeque::from([PrintAction::SilentFirstAck]),
        ..SimState::default()
    })
    .await;
    let err1 = print_job_at(
        silent1.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err1),
        Some(PrintFailure::PreStart { .. })
    ));
    silent1.stop();

    // 3. Silent 2nd ACK -> Uncertain (pixels already transmitted)
    let silent2 = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        default_status: framed_reply(&status_body("IDLE", "READY FOR PRINT", "NONE"), 0x00),
        print_actions: VecDeque::from([PrintAction::Accept {
            second_ack_code: 0,
            silent_second_ack: true,
        }]),
        ..SimState::default()
    })
    .await;
    let err2 = print_job_at(
        silent2.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err2),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            total_pages: 1,
            transmitted_pages: Some(1),
            ..
        })
    ));
    silent2.stop();

    // 4. Silent /status.xml during completion polling -> Uncertain after recovery timeout
    let silent_poll = SimServer::start(SimState {
        default_config: framed_reply(&config_body("3/8"), 0x00),
        status_replies: VecDeque::from([
            Some(framed_reply(
                &status_body("IDLE", "READY FOR PRINT", "NONE"),
                0x00,
            )),
            None,
            None,
            None,
            None,
        ]),
        default_status: Vec::new(),
        ..SimState::default()
    })
    .await;
    let err3 = print_job_at(
        silent_poll.addr,
        &page,
        &Vc500wPrintOptions::default(),
        FAST_TIMEOUTS,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err3),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            total_pages: 1,
            transmitted_pages: Some(1),
            ..
        })
    ));
    silent_poll.stop();
}
