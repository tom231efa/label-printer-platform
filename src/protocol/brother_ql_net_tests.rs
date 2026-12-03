//! Local loopback simulator tests for the Brother QL (`ql-g`) network transport:
//! SNMP + one-way TCP 9100 and two-way TCP notification flows, covering normal completion,
//! mid-print error, unresponsive device, and missing notifications.
use super::encoding_tests::make_rgba_png;
use super::net::{QlNetTarget, print_job_at, probe_at, socket_address};
use super::status_tests::ql_frame;
use super::*;
use crate::protocol::{device_state::PrintFailure, snmp::tests::reply};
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

const FAST_TIMEOUTS: QlLinkTimeouts = QlLinkTimeouts {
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

fn spawn_snmp_agent(
    socket: UdpSocket,
    mut next: impl FnMut(usize) -> Option<[u8; 32]> + Send + 'static,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut packet = [0_u8; 512];
        let mut seq = 0;
        loop {
            let (size, from) = socket.recv_from(&mut packet).await.unwrap();
            if let Some(frame) = next(seq) {
                let answer = reply(&packet[..size], &frame);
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

fn phase_frame(
    model: &QlModel,
    media_type: u8,
    w: u8,
    l: u8,
    status_type: u8,
    phase: u8,
) -> [u8; 32] {
    let mut f = ql_frame(model, media_type, w, l);
    f[18] = status_type;
    f[19] = phase;
    f
}

#[test]
fn endpoint_validation_requires_tcp_ip_and_port() {
    assert!(socket_address("tcp://127.0.0.1:9100").is_ok());
    assert!(socket_address("tcp://[::1]:9100").is_ok());
    for bad in [
        "tcp://printer.local:9100",
        "tcp://127.0.0.1",
        "tcp://127.0.0.1:0",
        "http://127.0.0.1:9100",
        "tcp://user@127.0.0.1:9100",
        "tcp://127.0.0.1:9100/raw",
        "tcp://127.0.0.1:9100?q=1",
    ] {
        assert!(socket_address(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn usb_only_ql_models_are_rejected_before_network_io() {
    let media_62 = find_media(&QL_800, "62").unwrap();
    let png = make_rgba_png(150, 696, &[]);
    for usb_only in [&QL_600, &QL_800, &QL_1100] {
        let m = find_media(usb_only, "62").unwrap();
        let err = print_job(
            "tcp://127.0.0.1:9100",
            usb_only,
            &[&png],
            m,
            &QlPrintOptions::default(),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            PrintFailure::find(&err),
            Some(PrintFailure::PreStart { busy: false, .. })
        ));
    }
    // Bad endpoint rejected cleanly too.
    assert!(
        print_job(
            "http://127.0.0.1:9100",
            &QL_820NWB,
            &[&png],
            media_62,
            &QlPrintOptions::default(),
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn probe_reads_snmp_without_touching_tcp_and_falls_back_to_tcp_esc_i_s() {
    // 1. SNMP agent present -> TCP port is never touched.
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let snmp_task = spawn_snmp_agent(udp, |_| Some(ql_frame(&QL_1110NWB, 0x0A, 102, 0)));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let touched = tokio::spawn(async move { listener.accept().await.is_ok() });

    let status = probe_at(tcp_addr, Some(agent_addr), FAST_TIMEOUTS)
        .await
        .unwrap();
    snmp_task.abort();
    assert_eq!(
        (
            status.series_code,
            status.model_code,
            status.media_width_code
        ),
        (0x34, 0x44, 102)
    );
    assert!(!touched.is_finished());
    touched.abort();

    // 2. No SNMP agent -> connects TCP, sends ESC i S once, reads fragmented 32B frame.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        assert_eq!(req, [0x1B, 0x69, 0x53]);
        let frame = ql_frame(&QL_820NWB, 0x4B, 29, 90);
        sock.write_all(&frame[..11]).await.unwrap();
        sock.write_all(&frame[11..]).await.unwrap();
    });
    let status = probe_at(tcp_addr, None, FAST_TIMEOUTS).await.unwrap();
    server.await.unwrap();
    assert_eq!(
        summarize(&status).loaded_media.matched_code.as_deref(),
        Some("29x90")
    );
}

#[tokio::test]
async fn snmp_one_way_network_print_completes_multipage_without_mid_print_esc_i_s() {
    let media_62 = find_media(&QL_820NWB, "62").unwrap();
    let png = make_rgba_png(150, 696, &[(5, 5, [0, 0, 0, 255])]);
    let opts = QlPrintOptions {
        compression: QlCompression::Tiff,
        ..QlPrintOptions::default()
    };
    let mut expected_opts = opts.clone();
    expected_opts.auto_status_notify = false; // One-way SNMP LAN sets ESC i ! 01.
    let expected_job = encode_job(&QL_820NWB, &[&png, &png], media_62, &expected_opts).unwrap();
    let page1_len = expected_job.pages[0].len();
    let total_len = page1_len + expected_job.pages[1].len();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let received = Arc::new(AtomicUsize::new(0));
    let sink = spawn_one_way_sink(listener, received.clone());

    let mut page_polls = [0_usize; 2];
    let snmp_task = spawn_snmp_agent(udp, move |_| {
        let bytes = received.load(Ordering::SeqCst);
        let idle = ql_frame(&QL_820NWB, 0x4A, 62, 0);
        let page = match bytes {
            0 => return Some(idle),
            n if n == page1_len => 0,
            n if n == total_len => 1,
            _ => return Some(idle),
        };
        page_polls[page] += 1;
        if matches!(page_polls[page], 2 | 3) {
            Some(phase_frame(&QL_820NWB, 0x4A, 62, 0, 0x00, 0x01))
        } else {
            Some(idle)
        }
    });

    let outcome = print_job_at(
        QlNetTarget {
            address: tcp_addr,
            agent: Some(agent_addr),
            timeouts: FAST_TIMEOUTS,
        },
        &QL_820NWB,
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
    // Strict rule: ESC i S is NEVER sent over TCP during one-way LAN printing.
    assert!(!wire.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));
}

#[tokio::test]
async fn two_way_tcp_normal_flow_handles_cooling_and_forbids_mid_print_status_requests() {
    let media_29x90 = find_media(&QL_810W, "29x90").unwrap();
    let png = make_rgba_png(991, 306, &[(0, 0, [0, 0, 0, 255])]);
    let opts = QlPrintOptions {
        compression: QlCompression::Tiff,
        ..QlPrintOptions::default()
    };
    let expected_job = encode_job(&QL_810W, &[&png, &png], media_29x90, &opts).unwrap();
    let p0 = expected_job.pages[0].clone();
    let p1 = expected_job.pages[1].clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        // Pre-print single ESC i S
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        assert_eq!(req, [0x1B, 0x69, 0x53]);
        sock.write_all(&ql_frame(&QL_810W, 0x4B, 29, 90))
            .await
            .unwrap();

        // Page 1 data, then Printing -> CoolingStarted -> CoolingFinished -> Completed -> Waiting
        let mut buf0 = vec![0_u8; p0.len()];
        sock.read_exact(&mut buf0).await.unwrap();
        assert_eq!(buf0, p0);
        assert!(!buf0.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));
        sock.write_all(&phase_frame(&QL_810W, 0x4B, 29, 90, 0x06, 0x01))
            .await
            .unwrap();
        let mut cool_s = ql_frame(&QL_810W, 0x4B, 29, 90);
        cool_s[18] = 0x05;
        cool_s[22] = 0x03;
        sock.write_all(&cool_s).await.unwrap();
        let mut cool_e = ql_frame(&QL_810W, 0x4B, 29, 90);
        cool_e[18] = 0x05;
        cool_e[22] = 0x04;
        sock.write_all(&cool_e).await.unwrap();
        sock.write_all(&phase_frame(&QL_810W, 0x4B, 29, 90, 0x01, 0x00))
            .await
            .unwrap();
        sock.write_all(&phase_frame(&QL_810W, 0x4B, 29, 90, 0x06, 0x00))
            .await
            .unwrap();

        // Page 2 data, then 3-frame completion
        let mut buf1 = vec![0_u8; p1.len()];
        sock.read_exact(&mut buf1).await.unwrap();
        assert_eq!(buf1, p1);
        assert!(!buf1.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));
        sock.write_all(&phase_frame(&QL_810W, 0x4B, 29, 90, 0x06, 0x01))
            .await
            .unwrap();
        sock.write_all(&phase_frame(&QL_810W, 0x4B, 29, 90, 0x01, 0x00))
            .await
            .unwrap();
        sock.write_all(&phase_frame(&QL_810W, 0x4B, 29, 90, 0x06, 0x00))
            .await
            .unwrap();
    });

    let outcome = print_job_at(
        QlNetTarget {
            address: tcp_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_810W,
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
async fn mid_print_error_stops_remaining_pages_and_reports_uncertain_outcome() {
    let media_62 = find_media(&QL_820NWB, "62").unwrap();
    let png = make_rgba_png(150, 696, &[]);
    let opts = QlPrintOptions::default();
    let encoded = encode_job(&QL_820NWB, &[&png, &png], media_62, &opts).unwrap();
    let p0_len = encoded.pages[0].len();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql_frame(&QL_820NWB, 0x4A, 62, 0))
            .await
            .unwrap();
        let mut buf0 = vec![0_u8; p0_len];
        sock.read_exact(&mut buf0).await.unwrap();
        // Printing starts, then cover opens mid-page!
        sock.write_all(&phase_frame(&QL_820NWB, 0x4A, 62, 0, 0x06, 0x01))
            .await
            .unwrap();
        let mut err = phase_frame(&QL_820NWB, 0x4A, 62, 0, 0x02, 0x01);
        err[9] = 0x10; // Cover open
        sock.write_all(&err).await.unwrap();
        // Page 2 must never be sent after the error.
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });

    let err = print_job_at(
        QlNetTarget {
            address: tcp_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_820NWB,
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
            assert!(message.contains("舱盖未关"), "{message}");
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
async fn unresponsive_device_and_missing_notifications_never_report_success() {
    let media_102 = find_media(&QL_1110NWB, "102").unwrap();
    let png = make_rgba_png(301, 1164, &[]);
    let opts = QlPrintOptions {
        compression: QlCompression::Tiff,
        ..QlPrintOptions::default()
    };
    let encoded = encode_job(&QL_1110NWB, &[&png], media_102, &opts).unwrap();
    let p0_len = encoded.pages[0].len();

    // 1. Unresponsive device during pre-print status query -> PreStart timeout.
    let silent_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent_addr = silent_listener.local_addr().unwrap();
    let silent_peer = tokio::spawn(async move {
        let (_sock, _) = silent_listener.accept().await.unwrap();
        std::future::pending::<()>().await;
    });
    let err = print_job_at(
        QlNetTarget {
            address: silent_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_1110NWB,
        &[&png],
        media_102,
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

    // 2. Missing PrintingCompleted notification on two-way TCP (only PhaseChange Printing sent) -> Uncertain timeout.
    let missing_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let missing_addr = missing_listener.local_addr().unwrap();
    let missing_peer = tokio::spawn(async move {
        let (mut sock, _) = missing_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql_frame(&QL_1110NWB, 0x0A, 102, 0))
            .await
            .unwrap();
        let mut buf = vec![0_u8; p0_len];
        sock.read_exact(&mut buf).await.unwrap();
        sock.write_all(&phase_frame(&QL_1110NWB, 0x0A, 102, 0, 0x06, 0x01))
            .await
            .unwrap();
        std::future::pending::<()>().await;
    });
    let err = print_job_at(
        QlNetTarget {
            address: missing_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_1110NWB,
        &[&png],
        media_102,
        &opts,
        None,
    )
    .await
    .unwrap_err();
    missing_peer.abort();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            ..
        })
    ));

    // 3. Missing WaitingToReceive after PrintingCompleted (peer closes early) -> Uncertain error.
    let half_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let half_addr = half_listener.local_addr().unwrap();
    let half_peer = tokio::spawn(async move {
        let (mut sock, _) = half_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql_frame(&QL_1110NWB, 0x0A, 102, 0))
            .await
            .unwrap();
        let mut buf = vec![0_u8; p0_len];
        sock.read_exact(&mut buf).await.unwrap();
        sock.write_all(&phase_frame(&QL_1110NWB, 0x0A, 102, 0, 0x06, 0x01))
            .await
            .unwrap();
        sock.write_all(&phase_frame(&QL_1110NWB, 0x0A, 102, 0, 0x01, 0x00))
            .await
            .unwrap();
        // Intentionally drop without sending PhaseChange(WaitingToReceive).
    });
    let err = print_job_at(
        QlNetTarget {
            address: half_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_1110NWB,
        &[&png],
        media_102,
        &opts,
        None,
    )
    .await
    .unwrap_err();
    half_peer.await.unwrap();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            ..
        })
    ));

    // 4. SNMP stays idle forever without ever showing printing activity -> Uncertain timeout.
    let snmp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let snmp_tcp = snmp_listener.local_addr().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let sink = spawn_one_way_sink(snmp_listener, Arc::new(AtomicUsize::new(0)));
    let agent = spawn_snmp_agent(udp, |_| Some(ql_frame(&QL_1110NWB, 0x0A, 102, 0)));
    let err = print_job_at(
        QlNetTarget {
            address: snmp_tcp,
            agent: Some(agent_addr),
            timeouts: FAST_TIMEOUTS,
        },
        &QL_1110NWB,
        &[&png],
        media_102,
        &opts,
        None,
    )
    .await
    .unwrap_err();
    agent.abort();
    let _ = sink.await;
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 0,
            ..
        })
    ));
}

#[tokio::test]
async fn pre_start_media_mismatch_stops_before_sending_any_print_bytes() {
    let media_102 = find_media(&QL_1110NWB, "102").unwrap();
    let png = make_rgba_png(301, 1164, &[]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let sink = spawn_one_way_sink(listener, Arc::new(AtomicUsize::new(0)));
    // Device actually has 62 mm loaded while job requests 102 mm.
    let agent = spawn_snmp_agent(udp, |_| Some(ql_frame(&QL_1110NWB, 0x0A, 62, 0)));

    let err = print_job_at(
        QlNetTarget {
            address: tcp_addr,
            agent: Some(agent_addr),
            timeouts: FAST_TIMEOUTS,
        },
        &QL_1110NWB,
        &[&png],
        media_102,
        &QlPrintOptions::default(),
        None,
    )
    .await
    .unwrap_err();
    agent.abort();
    assert!(sink.await.unwrap().is_empty());
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { busy: false, .. })
    ));
}

#[tokio::test]
async fn ql1115_dt_and_dk_same_width_mismatch_blocks_before_send_and_detects_mid_job_swap() {
    let dk102 = find_media(&QL_1115NWB, "102").unwrap();
    let dt102 = find_media(&QL_1115NWB, "dt102").unwrap();
    let png = make_rgba_png(301, 1164, &[]);

    // Both mismatch directions must block pre-start with zero bytes written to TCP.
    for (loaded_mt, requested_media) in [(0x8A_u8, dk102), (0x0A_u8, dt102)] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tcp_addr = listener.local_addr().unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let agent_addr = udp.local_addr().unwrap();
        let sink = spawn_one_way_sink(listener, Arc::new(AtomicUsize::new(0)));
        let agent = spawn_snmp_agent(udp, move |_| Some(ql_frame(&QL_1115NWB, loaded_mt, 102, 0)));

        let err = print_job_at(
            QlNetTarget {
                address: tcp_addr,
                agent: Some(agent_addr),
                timeouts: FAST_TIMEOUTS,
            },
            &QL_1115NWB,
            &[&png],
            requested_media,
            &QlPrintOptions::default(),
            None,
        )
        .await
        .unwrap_err();
        agent.abort();
        assert!(
            sink.await.unwrap().is_empty(),
            "zero bytes may be sent on DT/DK mismatch ({loaded_mt:#x} vs {})",
            requested_media.code
        );
        assert!(matches!(
            PrintFailure::find(&err),
            Some(PrintFailure::PreStart { busy: false, .. })
        ));
    }

    // Mid-job swap between DK (0x0A/0x0B) and DT (0x8A/0x8B) of identical dimensions is detected.
    let st_dk102 = parse_status(&ql_frame(&QL_1115NWB, 0x0A, 102, 0)).unwrap();
    let st_dt102 = parse_status(&ql_frame(&QL_1115NWB, 0x8A, 102, 0)).unwrap();
    let st_dk_dc = parse_status(&ql_frame(&QL_1115NWB, 0x0B, 102, 51)).unwrap();
    let st_dt_dc = parse_status(&ql_frame(&QL_1115NWB, 0x8B, 102, 51)).unwrap();
    assert!(super::net::same_media(&st_dk102, &st_dk102).is_ok());
    assert!(super::net::same_media(&st_dt102, &st_dt102).is_ok());
    assert!(super::net::same_media(&st_dk102, &st_dt102).is_err());
    assert!(super::net::same_media(&st_dt102, &st_dk102).is_err());
    assert!(super::net::same_media(&st_dk_dc, &st_dt_dc).is_err());
    assert!(super::net::same_media(&st_dt_dc, &st_dk_dc).is_err());
}
