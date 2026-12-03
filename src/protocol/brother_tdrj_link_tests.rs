//! Loopback simulator tests for the Brother TD / RJ networked TCP + SNMP transport covering:
//! - SNMP one-way LAN probe & multi-page completion (no `ESC i S` on TCP, `ESC i a FF` after last)
//! - Bidirectional TCP probe & multi-page completion with cooling/peeling notifications and strict
//!   absence of mid-print `ESC i S`
//! - Mid-print device error (both TCP and SNMP) -> `PrintFailure::Uncertain`
//! - Unresponsive / timeout peer -> `PrintFailure::Uncertain`
//! - Suppressed notifications (`DoNotNotify` pre-start rejection & silent peer uncertain failure)
//! - Pre-start rejection of non-networked models, model mismatch, and pre-print errors/busy state
use super::{
    encode_job,
    link::{LinkTimeouts, print_encoded_job_at, print_job, probe_at},
    media::MediaInfoInput,
    models::{BatteryFormat, TdRjModel, find_model},
    raster::{AutoStatusMode, TdRjPrintOptions},
    status::STATUS_FRAME_LEN,
};
use crate::protocol::{device_state::PrintFailure, snmp};
use image::{ImageBuffer, ImageFormat, Luma};
use std::{
    io::Cursor,
    net::{Ipv4Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
};

fn fast_timeouts() -> LinkTimeouts {
    LinkTimeouts {
        connect: Duration::from_secs(2),
        status: Duration::from_millis(500),
        write: Duration::from_secs(2),
        completion: Duration::from_millis(400),
        poll_start: Duration::from_millis(10),
        poll_steady: Duration::from_millis(20),
        poll_start_window: Duration::from_millis(80),
        snmp_attempts: 1,
        snmp_wait: Duration::from_millis(80),
    }
}

fn blank_png(width: u32, height: u32) -> Vec<u8> {
    let img = ImageBuffer::from_fn(width, height, |_, _| Luma([255_u8]));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

fn frame_for(
    model: &TdRjModel,
    state_type: u8,
    phase_type: u8,
    notification: u8,
) -> [u8; STATUS_FRAME_LEN] {
    let mut f = [0_u8; STATUS_FRAME_LEN];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = model.series_code;
    f[4] = model.model_code;
    f[5] = 0x30;
    f[6] = match model.capabilities.battery_format {
        BatteryFormat::None => 0x00,
        BatteryFormat::Legacy0To4 => 0x04,
        BatteryFormat::Td23xxByte6
        | BatteryFormat::RjModern
        | BatteryFormat::RjModernWithNoBattery => 0x30,
    };
    f[10] = 58;
    f[11] = 0x4A;
    f[14] = 0x3F;
    f[15] = model.capabilities.expected_mode_byte.unwrap_or(0x00);
    f[18] = state_type;
    f[19] = phase_type;
    f[22] = notification;
    f
}

async fn silent_udp_addr() -> (UdpSocket, SocketAddr) {
    let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = sock.local_addr().unwrap();
    (sock, addr)
}

fn count_esc_i_s(data: &[u8]) -> usize {
    data.windows(3).filter(|w| *w == [0x1B, 0x69, 0x53]).count()
}

#[tokio::test]
async fn snmp_one_way_lan_probe_and_multipage_print_succeed_without_tcp_esc_i_s() {
    let model = find_model("TD-4550DNWB").unwrap();
    let png = blank_png(200, 1164);
    let mut opts = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(420));
    opts.copies = 2;
    let job = encode_job(model, &[&png], &opts).unwrap();
    let p0_len = job.pages[0].len();
    let p1_len = job.pages[1].len();
    let trailer_len = job.job_trailer.len();

    let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let tcp_addr = tcp_listener.local_addr().unwrap();
    let snmp_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let snmp_addr = snmp_sock.local_addr().unwrap();

    // Probe reads SNMP only; TCP listener is untouched.
    let probe_ready = frame_for(model, 0x00, 0x00, 0x00);
    let snmp_probe = tokio::spawn(async move {
        let mut buf = [0_u8; 512];
        let (size, from) = snmp_sock.recv_from(&mut buf).await.unwrap();
        snmp_sock
            .send_to(&snmp::tests::reply(&buf[..size], &probe_ready), from)
            .await
            .unwrap();
        snmp_sock
    });
    let probed = probe_at(tcp_addr, snmp_addr, Some(model), fast_timeouts())
        .await
        .unwrap();
    assert_eq!(probed.model_name, "TD-4550DNWB");
    let snmp_sock = snmp_probe.await.unwrap();

    // Print sequence: Link::open probe (ready) + pre-print (ready) +
    // page 1 (printing -> idle) + page 2 (printing -> idle).
    let frames = vec![
        frame_for(model, 0x00, 0x00, 0x00),
        frame_for(model, 0x00, 0x00, 0x00),
        frame_for(model, 0x06, 0x01, 0x00),
        frame_for(model, 0x00, 0x00, 0x00),
        frame_for(model, 0x06, 0x01, 0x00),
        frame_for(model, 0x00, 0x00, 0x00),
    ];
    let snmp_task = tokio::spawn(async move {
        let mut buf = [0_u8; 512];
        for frame in frames {
            let (size, from) = snmp_sock.recv_from(&mut buf).await.unwrap();
            snmp_sock
                .send_to(&snmp::tests::reply(&buf[..size], &frame), from)
                .await
                .unwrap();
        }
    });

    let tcp_task = tokio::spawn(async move {
        let (mut stream, _) = tcp_listener.accept().await.unwrap();
        let mut received = Vec::new();
        stream.read_to_end(&mut received).await.unwrap();
        received
    });

    let final_status = print_encoded_job_at(tcp_addr, snmp_addr, model, job, fast_timeouts())
        .await
        .unwrap();
    assert_eq!(final_status.state_type, 0x00);

    snmp_task.await.unwrap();
    let received = tcp_task.await.unwrap();
    assert_eq!(received.len(), p0_len + p1_len + trailer_len);
    assert_eq!(
        count_esc_i_s(&received),
        0,
        "SNMP LAN mode must never send ESC i S on TCP"
    );
    assert_eq!(&received[received.len() - 4..], &[0x1B, 0x69, 0x61, 0xFF]);
}

#[tokio::test]
async fn bidirectional_tcp_completes_two_pages_with_cooling_and_zero_mid_print_esc_i_s() {
    let model = find_model("RJ-4250WB").unwrap();
    let png = blank_png(200, 788);
    let mut opts = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(420));
    opts.copies = 2;
    let job = encode_job(model, &[&png], &opts).unwrap();
    let p0_len = job.pages[0].len();
    let p1_len = job.pages[1].len();

    let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let tcp_addr = tcp_listener.local_addr().unwrap();
    let (_silent_udp, snmp_addr) = silent_udp_addr().await;

    let peer = tokio::spawn(async move {
        let (mut stream, _) = tcp_listener.accept().await.unwrap();
        // Pre-print ESC i S exactly once.
        let mut req = [0_u8; 3];
        stream.read_exact(&mut req).await.unwrap();
        assert_eq!(req, [0x1B, 0x69, 0x53]);
        stream
            .write_all(&frame_for(model, 0x00, 0x00, 0x00))
            .await
            .unwrap();

        // Read page 1 completely, then push printing -> cooling -> cooling done -> completed -> waiting.
        let mut p0 = vec![0_u8; p0_len];
        stream.read_exact(&mut p0).await.unwrap();
        assert_eq!(count_esc_i_s(&p0), 0);
        for f in [
            frame_for(model, 0x06, 0x01, 0x00),
            frame_for(model, 0x05, 0x01, 0x03),
            frame_for(model, 0x05, 0x01, 0x04),
            frame_for(model, 0x01, 0x00, 0x00),
            frame_for(model, 0x06, 0x00, 0x00),
        ] {
            stream.write_all(&f).await.unwrap();
        }

        // Read page 2 completely, push printing -> completed.
        let mut p1 = vec![0_u8; p1_len];
        stream.read_exact(&mut p1).await.unwrap();
        assert_eq!(count_esc_i_s(&p1), 0);
        stream
            .write_all(&frame_for(model, 0x06, 0x01, 0x00))
            .await
            .unwrap();
        stream
            .write_all(&frame_for(model, 0x01, 0x00, 0x00))
            .await
            .unwrap();

        // Read mandatory mode-restore trailer after page 2 completion.
        let mut trailer = [0_u8; 4];
        stream.read_exact(&mut trailer).await.unwrap();
        assert_eq!(trailer, [0x1B, 0x69, 0x61, 0xFF]);
    });

    let done = print_encoded_job_at(tcp_addr, snmp_addr, model, job, fast_timeouts())
        .await
        .unwrap();
    assert_eq!(done.state_type, 0x01);
    peer.await.unwrap();
}

#[tokio::test]
async fn mid_print_error_returns_uncertain_with_exact_confirmed_and_transmitted_counts() {
    let model = find_model("TD-2350D (203 dpi)").unwrap();
    let png = blank_png(156, 382);
    let mut opts = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    opts.copies = 2;
    let job = encode_job(model, &[&png], &opts).unwrap();
    let p0_len = job.pages[0].len();
    let p1_len = job.pages[1].len();

    let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let tcp_addr = tcp_listener.local_addr().unwrap();
    let (_silent_udp, snmp_addr) = silent_udp_addr().await;

    let peer = tokio::spawn(async move {
        let (mut stream, _) = tcp_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        stream.read_exact(&mut req).await.unwrap();
        stream
            .write_all(&frame_for(model, 0x00, 0x00, 0x00))
            .await
            .unwrap();

        let mut p0 = vec![0_u8; p0_len];
        stream.read_exact(&mut p0).await.unwrap();
        stream
            .write_all(&frame_for(model, 0x01, 0x00, 0x00))
            .await
            .unwrap();

        let mut p1 = vec![0_u8; p1_len];
        stream.read_exact(&mut p1).await.unwrap();
        let mut err_frame = frame_for(model, 0x02, 0x00, 0x00);
        err_frame[9] = 0x10; // Cover open
        stream.write_all(&err_frame).await.unwrap();
    });

    let err = print_encoded_job_at(tcp_addr, snmp_addr, model, job, fast_timeouts())
        .await
        .unwrap_err();
    match PrintFailure::find(&err).expect("typed PrintFailure") {
        PrintFailure::Uncertain {
            confirmed_pages,
            total_pages,
            transmitted_pages,
            observed,
            message,
        } => {
            assert_eq!(*confirmed_pages, 1);
            assert_eq!(*total_pages, 2);
            assert_eq!(*transmitted_pages, Some(2));
            assert!(message.contains("舱盖未关"), "{message}");
            assert_eq!(observed.as_ref().unwrap().status, "stopped");
        }
        other => panic!("expected Uncertain, got {other:?}"),
    }
    peer.await.unwrap();
}

#[tokio::test]
async fn unresponsive_timeout_and_suppressed_notifications_never_return_false_success() {
    let model = find_model("RJ-3250WB").unwrap();
    let png = blank_png(156, 382);

    // 1. Explicit DoNotNotify over bidirectional TCP is rejected PRE-START before writing print bytes.
    let mut no_notify = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    no_notify.auto_status = Some(AutoStatusMode::DoNotNotify);
    let job_no_notify = encode_job(model, &[&png], &no_notify).unwrap();
    let tcp_l1 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr1 = tcp_l1.local_addr().unwrap();
    let (_u1, snmp1) = silent_udp_addr().await;
    let written_bytes = Arc::new(AtomicUsize::new(0));
    let written_clone = Arc::clone(&written_bytes);
    let p1 = tokio::spawn(async move {
        let (mut stream, _) = tcp_l1.accept().await.unwrap();
        let mut buf = Vec::new();
        let _ = stream.read_to_end(&mut buf).await;
        written_clone.store(buf.len(), Ordering::SeqCst);
    });
    let err = print_encoded_job_at(addr1, snmp1, model, job_no_notify, fast_timeouts())
        .await
        .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));
    p1.await.unwrap();
    assert_eq!(written_bytes.load(Ordering::SeqCst), 0);

    // 2. Peer that stays silent after receiving page (simulating suppressed notifications / hang)
    // times out as PrintFailure::Uncertain, never Ok.
    let job_ok = encode_job(
        model,
        &[&png],
        &TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422)),
    )
    .unwrap();
    let page_len = job_ok.pages[0].len();
    let tcp_l2 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr2 = tcp_l2.local_addr().unwrap();
    let (_u2, snmp2) = silent_udp_addr().await;
    let p2 = tokio::spawn(async move {
        let (mut stream, _) = tcp_l2.accept().await.unwrap();
        let mut req = [0_u8; 3];
        stream.read_exact(&mut req).await.unwrap();
        stream
            .write_all(&frame_for(model, 0x00, 0x00, 0x00))
            .await
            .unwrap();
        let mut body = vec![0_u8; page_len];
        stream.read_exact(&mut body).await.unwrap();
        // Hold socket open silently until client times out.
        std::future::pending::<()>().await;
    });
    let err2 = print_encoded_job_at(addr2, snmp2, model, job_ok, fast_timeouts())
        .await
        .unwrap_err();
    match PrintFailure::find(&err2).expect("typed PrintFailure") {
        PrintFailure::Uncertain {
            confirmed_pages,
            total_pages,
            ..
        } => {
            assert_eq!((*confirmed_pages, *total_pages), (0, 1));
        }
        other => panic!("expected Uncertain timeout, got {other:?}"),
    }
    p2.abort();

    // 3. SNMP mode where printer never leaves idle also times out as Uncertain (never false Ok).
    let job_snmp = encode_job(
        model,
        &[&png],
        &TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422)),
    )
    .unwrap();
    let tcp_l3 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr3 = tcp_l3.local_addr().unwrap();
    let snmp_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let snmp3 = snmp_sock.local_addr().unwrap();
    let snmp_loop = tokio::spawn(async move {
        let idle = frame_for(model, 0x00, 0x00, 0x00);
        let mut buf = [0_u8; 512];
        while let Ok((size, from)) = snmp_sock.recv_from(&mut buf).await {
            let _ = snmp_sock
                .send_to(&snmp::tests::reply(&buf[..size], &idle), from)
                .await;
        }
    });
    let tcp_drain = tokio::spawn(async move {
        let (mut stream, _) = tcp_l3.accept().await.unwrap();
        let mut sink = Vec::new();
        let _ = stream.read_to_end(&mut sink).await;
    });
    let err3 = print_encoded_job_at(addr3, snmp3, model, job_snmp, fast_timeouts())
        .await
        .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err3),
        Some(PrintFailure::Uncertain { .. })
    ));
    snmp_loop.abort();
    tcp_drain.abort();
}

#[tokio::test]
async fn rejects_non_networked_models_and_pre_print_faults_before_writing_data() {
    // Non-networked models (TD-2020, RJ-4230B) rejected immediately before socket I/O.
    let td2020 = find_model("TD-2020").unwrap();
    let png = blank_png(157, 382);
    let opts = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    let err = print_job("tcp://127.0.0.1:9100", td2020, &[&png], &opts)
        .await
        .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { busy: false, .. })
    ));
    assert!(err.to_string().contains("不支持网络连接"));

    // Pre-print cooling status rejects as recoverable PreStart { busy: true } without writing page.
    let model = find_model("TD-2120N").unwrap();
    let job = encode_job(model, &[&png], &opts).unwrap();
    let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let tcp_addr = tcp_listener.local_addr().unwrap();
    let (_u, snmp_addr) = silent_udp_addr().await;
    let peer = tokio::spawn(async move {
        let (mut stream, _) = tcp_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        stream.read_exact(&mut req).await.unwrap();
        stream
            .write_all(&frame_for(model, 0x00, 0x00, 0x03))
            .await
            .unwrap();
        let mut extra = Vec::new();
        let _ = stream.read_to_end(&mut extra).await;
        extra
    });
    let err2 = print_encoded_job_at(tcp_addr, snmp_addr, model, job, fast_timeouts())
        .await
        .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err2),
        Some(PrintFailure::PreStart { busy: true, .. })
    ));
    assert!(
        peer.await.unwrap().is_empty(),
        "must not send print bytes after pre-start rejection"
    );

    // Pre-print model mismatch rejects pre-start without writing any print data.
    let other_model = find_model("TD-2125N").unwrap();
    let job_mismatch = encode_job(model, &[&png], &opts).unwrap();
    let tcp_l2 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr2 = tcp_l2.local_addr().unwrap();
    let (_u2, snmp_addr2) = silent_udp_addr().await;
    let peer2 = tokio::spawn(async move {
        let (mut stream, _) = tcp_l2.accept().await.unwrap();
        let mut req = [0_u8; 3];
        stream.read_exact(&mut req).await.unwrap();
        stream
            .write_all(&frame_for(other_model, 0x00, 0x00, 0x00))
            .await
            .unwrap();
        let mut extra = Vec::new();
        let _ = stream.read_to_end(&mut extra).await;
        extra
    });
    let err3 = print_encoded_job_at(addr2, snmp_addr2, model, job_mismatch, fast_timeouts())
        .await
        .unwrap_err();
    assert!(matches!(
        PrintFailure::find(&err3),
        Some(PrintFailure::PreStart { busy: false, .. })
    ));
    assert!(err3.to_string().contains("型号与配置不符"));
    assert!(peer2.await.unwrap().is_empty());
}
