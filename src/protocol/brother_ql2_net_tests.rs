//! Local loopback simulator tests for the Brother QL2 (`ql2-bson`) network transport:
//! SNMP status + SNMP 154-byte BSON media-chip read-only query, one-way TCP 9100 + SNMP print,
//! two-way TCP notification print, mid-print errors (including extended errors), unresponsive
//! devices, media mismatch, Mode 9 capability check, and job cancellation.
use super::{
    chip::{Ql2MediaChipV1, encode_bson_media_chip},
    encoding::{Ql2Compression, Ql2PrintOptions, cancel_command, encode_job},
    encoding_tests::make_rgba_png,
    media::find_media,
    models::{
        BROTHER_SNMP_MEDIA_CHIP_OID, BROTHER_SNMP_STATUS_OID, QL_2010, QL_2110, QL_2140NW,
        QL_2150NWB, QL_4110, QL_4150NWB, QL2_SERIES_CODE, Ql2Model,
    },
    net::{
        Ql2LinkTimeouts, Ql2NetTarget, build_snmp_test_reply, cancel_job_at,
        encode_oid_arcs_for_test, print_job, print_job_at, probe_at, probe_media_chip_at,
        requested_snmp_oid, socket_address,
    },
    status::summarize,
};
use crate::protocol::device_state::PrintFailure;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
    task::JoinHandle,
};

const FAST_TIMEOUTS: Ql2LinkTimeouts = Ql2LinkTimeouts {
    connect: Duration::from_millis(300),
    status: Duration::from_millis(250),
    write: Duration::from_millis(500),
    completion: Duration::from_millis(350),
    poll_start: Duration::from_millis(20),
    poll_steady: Duration::from_millis(40),
    poll_start_window: Duration::from_millis(80),
    snmp_attempts: 1,
    snmp_wait: Duration::from_millis(120),
};

fn ql2_frame(model: &Ql2Model, media_type: u8, width: u8, length: u8) -> [u8; 32] {
    let mut frame = [0_u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = QL2_SERIES_CODE;
    frame[4] = model.model_code;
    frame[5] = 0x30;
    frame[10] = width;
    frame[11] = media_type;
    frame[15] = 0x01; // Mode 9 supported
    frame[16] = 0x37; // 100.0% remaining
    frame[17] = length;
    frame[18] = 0x00; // ReplyToRequest
    frame[25] = 0x01; // Monochrome roll
    frame
}

fn phase_frame(
    model: &Ql2Model,
    media: (u8, u8, u8),
    status_type: u8,
    phase_type: u8,
    phase_number: u16,
) -> [u8; 32] {
    let mut f = ql2_frame(model, media.0, media.1, media.2);
    let [phase_hi, phase_lo] = phase_number.to_be_bytes();
    f[18] = status_type;
    f[19] = phase_type;
    f[20] = phase_hi;
    f[21] = phase_lo;
    f
}

fn spawn_snmp_agent(
    socket: UdpSocket,
    mut respond: impl FnMut(&[u8], usize) -> Option<Vec<u8>> + Send + 'static,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut packet = [0_u8; 1024];
        let mut seq = 0;
        loop {
            let (size, from) = socket.recv_from(&mut packet).await.unwrap();
            let req = &packet[..size];
            let oid = requested_snmp_oid(req);
            if let Some(payload) = respond(&oid, seq) {
                let answer = build_snmp_test_reply(req, None, &payload);
                socket.send_to(&answer, from).await.unwrap();
            }
            seq += 1;
        }
    })
}

fn spawn_one_way_sink(listener: TcpListener, received: Arc<AtomicUsize>) -> JoinHandle<Vec<u8>> {
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        let mut buf = [0_u8; 4096];
        loop {
            let n = socket.read(&mut buf).await.unwrap();
            if n == 0 {
                return data;
            }
            data.extend_from_slice(&buf[..n]);
            received.store(data.len(), Ordering::SeqCst);
        }
    })
}

fn sample_chip_62mm() -> Ql2MediaChipV1 {
    Ql2MediaChipV1 {
        paper_size_id: 259,
        product_name_mm: "62mm".to_owned(),
        product_name_inch: "2.4 in".to_owned(),
        tape_width_cent_inch: 244,
        tape_length_cent_inch: 0,
        media_total_length_mm: 30_480,
        media_constraints: 0,
        media_shape_type: 1,
        effective_print_width_cent_mm: 5_900,
        head_dot_count: 720,
        media_color_type: 0,
        text_color_1_rgb: [0x00, 0x00, 0x00],
        text_color_2_rgb: [0x00, 0x00, 0x00],
        background_color_rgb: [0xFF, 0xFF, 0xFF],
        header_paper_begin_cent_mm: 0,
        header_printable_begin_cent_mm: 100,
        header_guarantee_begin_cent_mm: 100,
        header_guarantee_end_cent_mm: 6_100,
        header_printable_end_cent_mm: 6_100,
        header_paper_end_cent_mm: 6_200,
        header_paper_begin_dot: 0,
        header_printable_begin_dot: 12,
        header_guarantee_begin_dot: 12,
        header_guarantee_end_dot: 709,
        header_printable_end_dot: 709,
        header_paper_end_dot: 720,
        feeder_paper_begin_cent_mm: 0,
        feeder_printable_begin_cent_mm: 300,
        feeder_guarantee_begin_cent_mm: 300,
        feeder_guarantee_end_cent_mm: 0,
        feeder_printable_end_cent_mm: 0,
        feeder_paper_end_cent_mm: 0,
        approximate_label_gap_cent_mm: 0,
        feeder_paper_begin_dot: 0,
        feeder_printable_begin_dot: 35,
        feeder_guarantee_begin_dot: 35,
        feeder_guarantee_end_dot: 0,
        feeder_printable_end_dot: 0,
        feeder_paper_end_dot: 0,
        manufacturer_id: 1,
        tape_width_mm: 62,
        tape_length_mm: 0,
    }
}

#[test]
fn endpoint_validation_enforces_tcp_ip_and_port() {
    assert!(socket_address("tcp://192.0.2.10:9100").is_ok());
    assert!(socket_address("tcp://[2001:db8::10]:9100").is_ok());
    for bad in [
        "tcp://printer.example:9100",
        "tcp://192.0.2.10",
        "tcp://192.0.2.10:0",
        "http://192.0.2.10:9100",
        "tcp://user@192.0.2.10:9100",
        "tcp://192.0.2.10:9100/raw",
        "tcp://192.0.2.10:9100?q=1",
    ] {
        assert!(socket_address(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn usb_only_ql2_models_are_rejected_before_network_io() {
    for usb_only in [&QL_2010, &QL_2110, &QL_4110] {
        let media = find_media(usb_only, "62").unwrap();
        let png = make_rgba_png(230, media.printable_pins, &[]);
        let err = print_job(
            "tcp://192.0.2.20:9100",
            usb_only,
            &[&png],
            media,
            &Ql2PrintOptions::default_for(usb_only),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            PrintFailure::find(&err),
            Some(PrintFailure::PreStart { busy: false, .. })
        ));
    }
}

#[tokio::test]
async fn probe_status_and_154byte_bson_media_chip_over_snmp_without_touching_tcp() {
    let status_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_STATUS_OID);
    let chip_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_MEDIA_CHIP_OID);
    let expected_chip = sample_chip_62mm();
    let chip_bson = encode_bson_media_chip(&expected_chip).unwrap().to_vec();

    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let snmp_task = spawn_snmp_agent(udp, move |asked, _| {
        if asked == status_oid {
            Some(ql2_frame(&QL_4150NWB, 0x0A, 104, 0).to_vec())
        } else if asked == chip_oid {
            Some(chip_bson.clone())
        } else {
            None
        }
    });

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let touched = tokio::spawn(async move { listener.accept().await.is_ok() });

    let status = probe_at(tcp_addr, Some(agent_addr), FAST_TIMEOUTS)
        .await
        .unwrap();
    let chip = probe_media_chip_at(agent_addr, FAST_TIMEOUTS.snmp_patience())
        .await
        .unwrap();
    snmp_task.abort();

    assert_eq!(
        (
            status.series_code,
            status.model_code,
            status.media_width_code
        ),
        (0x44, 0x37, 104)
    );
    assert_eq!(chip, expected_chip);
    assert_eq!(
        chip.summarize(Some(&QL_2140NW))
            .matched_catalog_code
            .as_deref(),
        Some("62")
    );
    assert!(!touched.is_finished());
    touched.abort();

    // TCP fallback when SNMP does not exist: sends ESC i S once and reads fragmented 32B reply.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        assert_eq!(req, [0x1B, 0x69, 0x53]);
        let frame = ql2_frame(&QL_2140NW, 0x4B, 29, 90);
        sock.write_all(&frame[..9]).await.unwrap();
        sock.write_all(&frame[9..]).await.unwrap();
    });
    let fallback = probe_at(tcp_addr, None, FAST_TIMEOUTS).await.unwrap();
    server.await.unwrap();
    assert_eq!(
        summarize(&fallback).loaded_media.matched_code.as_deref(),
        Some("29x90")
    );
}

#[tokio::test]
async fn snmp_one_way_print_completes_multipage_without_mid_print_esc_i_s() {
    let media_62 = find_media(&QL_2150NWB, "62").unwrap();
    let png = make_rgba_png(120, 697, &[(5, 5, [0, 0, 0, 255])]);
    let opts = Ql2PrintOptions {
        compression: Ql2Compression::Mode9,
        ..Ql2PrintOptions::default_for(&QL_2150NWB)
    };
    let mut expected_opts = opts.clone();
    expected_opts.auto_status_notify = false; // One-way SNMP LAN patches ESC i ! 01.
    let expected_job = encode_job(&QL_2150NWB, &[&png, &png], media_62, &expected_opts).unwrap();
    let page1_len = expected_job.pages[0].len();
    let total_len = page1_len + expected_job.pages[1].len();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let received = Arc::new(AtomicUsize::new(0));
    let sink = spawn_one_way_sink(listener, received.clone());

    let mut page_polls = [0_usize; 2];
    let snmp_task = spawn_snmp_agent(udp, move |_, _| {
        let bytes = received.load(Ordering::SeqCst);
        let idle = ql2_frame(&QL_2150NWB, 0x4A, 62, 0);
        let page = match bytes {
            0 => return Some(idle.to_vec()),
            n if n == page1_len => 0,
            n if n == total_len => 1,
            _ => return Some(idle.to_vec()),
        };
        page_polls[page] += 1;
        if matches!(page_polls[page], 2 | 3) {
            Some(phase_frame(&QL_2150NWB, (0x4A, 62, 0), 0x00, 0x01, 0x0014).to_vec())
        } else {
            Some(idle.to_vec())
        }
    });

    let outcome = print_job_at(
        Ql2NetTarget {
            address: tcp_addr,
            agent: Some(agent_addr),
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png, &png],
        media_62,
        &opts,
        None,
    )
    .await
    .unwrap();
    let wire = sink.await.unwrap();
    snmp_task.abort();

    assert_eq!(outcome.total_pages, 2);
    assert_eq!(outcome.completed_pages, 2);
    assert!(outcome.final_summary.can_print);
    let expected_wire = [
        expected_job.pages[0].as_slice(),
        expected_job.pages[1].as_slice(),
    ]
    .concat();
    assert_eq!(wire, expected_wire);
    // Strict rule: ESC i S must NEVER appear on the one-way print stream.
    assert!(!wire.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));
}

#[tokio::test]
async fn two_way_tcp_print_handles_cooling_and_forbids_mid_print_status_requests() {
    let media_29x90 = find_media(&QL_2140NW, "29x90").unwrap();
    let png = make_rgba_png(993, 307, &[(0, 0, [0, 0, 0, 255])]);
    let opts = Ql2PrintOptions::default_for(&QL_2140NW);
    let expected_job = encode_job(&QL_2140NW, &[&png, &png], media_29x90, &opts).unwrap();
    let p0 = expected_job.pages[0].clone();
    let p1 = expected_job.pages[1].clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        assert_eq!(req, [0x1B, 0x69, 0x53]);
        sock.write_all(&ql2_frame(&QL_2140NW, 0x4B, 29, 90))
            .await
            .unwrap();

        let mut buf0 = vec![0_u8; p0.len()];
        sock.read_exact(&mut buf0).await.unwrap();
        assert_eq!(buf0, p0);
        assert!(!buf0.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));
        sock.write_all(&phase_frame(&QL_2140NW, (0x4B, 29, 90), 0x06, 0x01, 0x0014))
            .await
            .unwrap();
        let mut cool_s = ql2_frame(&QL_2140NW, 0x4B, 29, 90);
        cool_s[18] = 0x05;
        cool_s[22] = 0x03;
        sock.write_all(&cool_s).await.unwrap();
        let mut cool_e = ql2_frame(&QL_2140NW, 0x4B, 29, 90);
        cool_e[18] = 0x05;
        cool_e[22] = 0x04;
        sock.write_all(&cool_e).await.unwrap();
        sock.write_all(&phase_frame(&QL_2140NW, (0x4B, 29, 90), 0x01, 0x00, 0x0000))
            .await
            .unwrap();
        sock.write_all(&phase_frame(&QL_2140NW, (0x4B, 29, 90), 0x06, 0x00, 0x0000))
            .await
            .unwrap();

        let mut buf1 = vec![0_u8; p1.len()];
        sock.read_exact(&mut buf1).await.unwrap();
        assert_eq!(buf1, p1);
        assert!(!buf1.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));
        sock.write_all(&phase_frame(&QL_2140NW, (0x4B, 29, 90), 0x06, 0x01, 0x0000))
            .await
            .unwrap();
        sock.write_all(&phase_frame(&QL_2140NW, (0x4B, 29, 90), 0x01, 0x00, 0x0000))
            .await
            .unwrap();
        sock.write_all(&phase_frame(&QL_2140NW, (0x4B, 29, 90), 0x06, 0x00, 0x0000))
            .await
            .unwrap();
    });

    let outcome = print_job_at(
        Ql2NetTarget {
            address: tcp_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2140NW,
        &[&png, &png],
        media_29x90,
        &opts,
        None,
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(outcome.total_pages, 2);
    assert_eq!(outcome.completed_pages, 2);
    assert!(outcome.final_summary.can_print);
}

#[tokio::test]
async fn mid_print_extended_error_stops_job_and_reports_uncertain_outcome() {
    let media_62 = find_media(&QL_2150NWB, "62").unwrap();
    let png = make_rgba_png(120, 697, &[]);
    let opts = Ql2PrintOptions::default_for(&QL_2150NWB);
    let encoded = encode_job(&QL_2150NWB, &[&png, &png], media_62, &opts).unwrap();
    let p0_len = encoded.pages[0].len();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql2_frame(&QL_2150NWB, 0x4A, 62, 0))
            .await
            .unwrap();
        let mut buf0 = vec![0_u8; p0_len];
        sock.read_exact(&mut buf0).await.unwrap();
        sock.write_all(&phase_frame(&QL_2150NWB, (0x4A, 62, 0), 0x06, 0x01, 0x0014))
            .await
            .unwrap();
        // Mid-print byte 7 extended error: 0x26 (transport motor slow / label jam)
        let mut err = phase_frame(&QL_2150NWB, (0x4A, 62, 0), 0x02, 0x01, 0x0014);
        err[7] = 0x26;
        sock.write_all(&err).await.unwrap();
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });

    let err = print_job_at(
        Ql2NetTarget {
            address: tcp_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png, &png],
        media_62,
        &opts,
        None,
    )
    .await
    .unwrap_err();
    server.await.unwrap();
    match PrintFailure::find(&err) {
        Some(PrintFailure::Uncertain {
            message,
            confirmed_pages,
            total_pages,
            transmitted_pages,
            observed,
        }) => {
            assert!(message.contains("卡纸"), "{message}");
            assert_eq!(
                (*confirmed_pages, *total_pages, *transmitted_pages),
                (0, 2, Some(1))
            );
            assert!(observed.is_some());
        }
        other => panic!("expected uncertain failure, got {other:?}"),
    }
}

#[tokio::test]
async fn unresponsive_device_media_mismatch_mode9_gate_and_cancel_command() {
    let media_104 = find_media(&QL_4150NWB, "103.6").unwrap();
    let png = make_rgba_png(230, 1200, &[]);
    let opts = Ql2PrintOptions::default_for(&QL_4150NWB);

    // 1. Unresponsive device during pre-print status query -> PreStart timeout.
    let silent_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent_addr = silent_listener.local_addr().unwrap();
    let silent_peer = tokio::spawn(async move {
        let (_sock, _) = silent_listener.accept().await.unwrap();
        std::future::pending::<()>().await;
    });
    let err = print_job_at(
        Ql2NetTarget {
            address: silent_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_4150NWB,
        &[&png],
        media_104,
        &opts,
        None,
    )
    .await
    .unwrap_err();
    silent_peer.abort();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));

    // 2. Loaded media mismatch (62 mm loaded vs 103.6 mm requested) -> PreStart before any page write.
    let mismatch_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mismatch_addr = mismatch_listener.local_addr().unwrap();
    let mismatch_peer = tokio::spawn(async move {
        let (mut sock, _) = mismatch_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql2_frame(&QL_4150NWB, 0x0A, 62, 0))
            .await
            .unwrap();
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let err = print_job_at(
        Ql2NetTarget {
            address: mismatch_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_4150NWB,
        &[&png],
        media_104,
        &opts,
        None,
    )
    .await
    .unwrap_err();
    mismatch_peer.await.unwrap();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));

    // 3. Mode 9 requested when device status byte 15 bit 0 == 0 -> PreStart rejection.
    let no_m9_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let no_m9_addr = no_m9_listener.local_addr().unwrap();
    let no_m9_peer = tokio::spawn(async move {
        let (mut sock, _) = no_m9_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        let mut frame = ql2_frame(&QL_4150NWB, 0x0A, 104, 0);
        frame[15] = 0x00; // Mode 9 not advertised
        sock.write_all(&frame).await.unwrap();
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let opts_m9 = Ql2PrintOptions {
        compression: Ql2Compression::Mode9,
        ..opts
    };
    let err = print_job_at(
        Ql2NetTarget {
            address: no_m9_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_4150NWB,
        &[&png],
        media_104,
        &opts_m9,
        None,
    )
    .await
    .unwrap_err();
    no_m9_peer.await.unwrap();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));

    // 4. cancel_job_at sends exact 661 zeros + 1B 69 18.
    let cancel_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cancel_addr = cancel_listener.local_addr().unwrap();
    let cancel_peer = tokio::spawn(async move {
        let (mut sock, _) = cancel_listener.accept().await.unwrap();
        let mut buf = Vec::new();
        sock.read_to_end(&mut buf).await.unwrap();
        buf
    });
    cancel_job_at(cancel_addr, FAST_TIMEOUTS).await.unwrap();
    let sent = cancel_peer.await.unwrap();
    assert_eq!(sent, cancel_command());

    // 5. Two-color job rejected PreStart when status byte 25 reports monochrome roll (0x01).
    let media_62 = find_media(&QL_2150NWB, "62").unwrap();
    let png_62 = make_rgba_png(120, 697, &[(0, 0, [230, 0, 0, 255])]);
    let mono_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mono_addr = mono_listener.local_addr().unwrap();
    let mono_peer = tokio::spawn(async move {
        let (mut sock, _) = mono_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql2_frame(&QL_2150NWB, 0x4A, 62, 0))
            .await
            .unwrap();
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let opts_bicolor = Ql2PrintOptions {
        two_color: true,
        ..Ql2PrintOptions::default_for(&QL_2150NWB)
    };
    let err = print_job_at(
        Ql2NetTarget {
            address: mono_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png_62],
        media_62,
        &opts_bicolor,
        None,
    )
    .await
    .unwrap_err();
    mono_peer.await.unwrap();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));

    // 6. Missing completion notification on two-way TCP -> Uncertain timeout (never success).
    let encoded_62 = encode_job(
        &QL_2150NWB,
        &[&png_62],
        media_62,
        &Ql2PrintOptions::default_for(&QL_2150NWB),
    )
    .unwrap();
    let p0_len = encoded_62.pages[0].len();
    let hang_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hang_addr = hang_listener.local_addr().unwrap();
    let hang_peer = tokio::spawn(async move {
        let (mut sock, _) = hang_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql2_frame(&QL_2150NWB, 0x4A, 62, 0))
            .await
            .unwrap();
        let mut buf = vec![0_u8; p0_len];
        sock.read_exact(&mut buf).await.unwrap();
        sock.write_all(&phase_frame(&QL_2150NWB, (0x4A, 62, 0), 0x06, 0x01, 0x0014))
            .await
            .unwrap();
        std::future::pending::<()>().await;
    });
    let err = print_job_at(
        Ql2NetTarget {
            address: hang_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png_62],
        media_62,
        &Ql2PrintOptions::default_for(&QL_2150NWB),
        None,
    )
    .await
    .unwrap_err();
    hang_peer.abort();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            total_pages: 1,
            ..
        })
    ));
}

#[tokio::test]
async fn probe_with_chip_and_auto_compression_select_mode9_or_tiff_from_live_status() {
    use super::net::{print_job_auto_at, probe_with_chip_at};

    // 1. probe_with_chip_at reads SNMP status + 154B BSON chip without touching TCP 9100.
    let status_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_STATUS_OID);
    let chip_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_MEDIA_CHIP_OID);
    let chip_bson = encode_bson_media_chip(&sample_chip_62mm())
        .unwrap()
        .to_vec();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let snmp_task = spawn_snmp_agent(udp, move |asked, _| {
        if asked == status_oid {
            Some(ql2_frame(&QL_2150NWB, 0x4A, 62, 0).to_vec())
        } else if asked == chip_oid {
            Some(chip_bson.clone())
        } else {
            None
        }
    });
    let guard = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let guard_addr = guard.local_addr().unwrap();
    let touched = tokio::spawn(async move { guard.accept().await.is_ok() });
    let (status, chip) =
        probe_with_chip_at(guard_addr, Some(agent_addr), &QL_2150NWB, FAST_TIMEOUTS)
            .await
            .unwrap();
    snmp_task.abort();
    assert!(!touched.is_finished());
    touched.abort();
    assert_eq!(status.model_code, QL_2150NWB.model_code);
    assert_eq!(chip.unwrap().total_length_mm, 30_480);

    // 2. print_job_auto_at switches between Mode 9 (mode_flags=0x01) and TIFF (mode_flags=0x00).
    let media_62 = find_media(&QL_2150NWB, "62").unwrap();
    let png_62 = make_rgba_png(
        220,
        media_62.printable_pins,
        &[(20, 20, [0, 0, 0, 255]), (80, 120, [0, 0, 0, 255])],
    );
    for (mode9_flag, expected_cmd) in [(0x01u8, [0x4D, 0x06]), (0x00u8, [0x4D, 0x02])] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let peer = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0_u8; 3];
            sock.read_exact(&mut req).await.unwrap();
            let mut init = ql2_frame(&QL_2150NWB, 0x4A, 62, 0);
            init[15] = mode9_flag;
            sock.write_all(&init).await.unwrap();
            let mut received = Vec::new();
            let mut chunk = [0_u8; 4096];
            loop {
                let n = sock.read(&mut chunk).await.unwrap();
                received.extend_from_slice(&chunk[..n]);
                if received.ends_with(&[0x1A]) {
                    break;
                }
            }
            for (st, ph, pn) in [(0x06, 0x01, 0), (0x01, 0x00, 0), (0x06, 0x00, 0)] {
                sock.write_all(&phase_frame(&QL_2150NWB, (0x4A, 62, 0), st, ph, pn))
                    .await
                    .unwrap();
            }
            received
        });
        let outcome = print_job_auto_at(
            Ql2NetTarget {
                address: addr,
                agent: None,
                timeouts: FAST_TIMEOUTS,
            },
            &QL_2150NWB,
            &[&png_62],
            media_62,
            &Ql2PrintOptions::default_for(&QL_2150NWB),
            None,
        )
        .await
        .unwrap();
        let wire = peer.await.unwrap();
        assert_eq!(outcome.completed_pages, 1);
        assert!(
            wire.windows(2).any(|w| w == expected_cmd),
            "mode9_flag={mode9_flag:#x}"
        );
    }
}
