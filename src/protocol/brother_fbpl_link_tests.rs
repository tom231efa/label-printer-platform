//! Loopback TCP 9100 and UDP SNMP simulator tests for the Brother FBPL network link.

use super::{
    encoding::{FbplRawBitmap, encode_raw_bitmap_job},
    options::{FbplLabelSize, FbplMediaMode, FbplOptions},
    status::{
        CMD_MODEL_INQUIRY, CMD_STATUS_EXTENDED, CMD_STATUS_IMMEDIATE, FbplConsumableLevel,
        FbplStatusSource,
    },
    transport::{
        FbplTransportTimeouts, poll_completion_snmp, print_encoded_job_with, print_job,
        probe_model, probe_snmp_at, probe_tcp_with, request_immediate_status,
    },
};
use crate::protocol::{device_state::PrintFailure, snmp};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
    task::JoinHandle,
};

fn fast_timeouts() -> FbplTransportTimeouts {
    FbplTransportTimeouts {
        status: Duration::from_millis(300),
        write: Duration::from_secs(2),
        completion: Duration::from_millis(800),
        poll_start: Duration::from_millis(15),
        poll_steady: Duration::from_millis(30),
        poll_start_window: Duration::from_millis(100),
    }
}

fn frame_8b(b1: u8, b2: u8, b3: u8, b4: u8) -> [u8; 8] {
    [0x02, b1, b2, b3, b4, 0x03, 0x0D, 0x0A]
}

fn sample_job(model: &str) -> super::encoding::FbplEncodedJob {
    let opts = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    encode_raw_bitmap_job(
        model,
        &[FbplRawBitmap {
            width_px: 8,
            height_px: 2,
            black_is_one: &[0xAA, 0x55],
        }],
        &opts,
    )
    .unwrap()
}

/// Starts a loopback FBPL TCP printer simulator that handles `<ESC>!S`, `~!T\r\n`, and records
/// all non-query print payload bytes.
async fn spawn_fbpl_tcp_sim(
    mut status_fn: impl FnMut(usize, usize) -> Option<[u8; 8]> + Send + 'static,
    model_reply: Option<&'static [u8]>,
) -> (String, Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let received = Arc::new(Mutex::new(Vec::<u8>::new()));
    let recorded = received.clone();
    let task = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buf = Vec::<u8>::new();
        let mut chunk = [0_u8; 1024];
        let mut polls = 0_usize;
        loop {
            let Ok(n) = socket.read(&mut chunk).await else {
                return;
            };
            if n == 0 {
                return;
            }
            buf.extend_from_slice(&chunk[..n]);
            while !buf.is_empty() {
                if buf.starts_with(&CMD_STATUS_EXTENDED) {
                    buf.drain(..CMD_STATUS_EXTENDED.len());
                    let print_len = recorded.lock().unwrap().len();
                    let reply = status_fn(polls, print_len);
                    polls += 1;
                    if let Some(frame) = reply {
                        if socket.write_all(&frame).await.is_err() {
                            return;
                        }
                    } else {
                        // Simulate an unresponsive device by staying silent until closed.
                        std::future::pending::<()>().await;
                    }
                } else if buf.starts_with(CMD_MODEL_INQUIRY) {
                    buf.drain(..CMD_MODEL_INQUIRY.len());
                    if let Some(reply) = model_reply {
                        let _ = socket.write_all(reply).await;
                    }
                } else if (buf.len() < CMD_STATUS_EXTENDED.len() && buf[0] == 0x1b)
                    || (buf.len() < CMD_MODEL_INQUIRY.len() && buf[0] == b'~')
                {
                    break;
                } else {
                    // Consume print data up to any embedded `<ESC>!S` or `~!T` query.
                    let cut = buf
                        .windows(3)
                        .position(|w| w == CMD_STATUS_EXTENDED)
                        .or_else(|| buf.windows(5).position(|w| w == CMD_MODEL_INQUIRY))
                        .unwrap_or(buf.len());
                    if cut == 0 {
                        break;
                    }
                    let taken: Vec<u8> = buf.drain(..cut).collect();
                    recorded.lock().unwrap().extend_from_slice(&taken);
                }
            }
        }
    });
    (endpoint, received, task)
}

#[tokio::test]
async fn tcp_print_completes_after_activity_then_error_free_normal() {
    let job = sample_job("TD-4420TN");
    let expected_len = job.bytes.len();
    let (endpoint, received, sim) = spawn_fbpl_tcp_sim(
        move |poll, print_bytes| {
            if print_bytes == 0 {
                return Some(frame_8b(0x40, 0x40, 0x40, 0x40));
            }
            if print_bytes < expected_len {
                return Some(frame_8b(0x57, 0x40, 0x40, 0x40)); // Imaging
            }
            match poll {
                1 => Some(frame_8b(0x57, 0x40, 0x40, 0x40)), // Imaging
                2 => Some(frame_8b(0x50, 0x40, 0x40, 0x40)), // Printing batch
                3 => Some(frame_8b(0x43, 0x40, 0x40, 0x40)), // Cutting
                _ => Some(frame_8b(0x40, 0x40, 0x40, 0x40)), // Normal
            }
        },
        None,
    )
    .await;

    let receipt = print_encoded_job_with(&endpoint, &job, fast_timeouts())
        .await
        .unwrap();
    sim.abort();

    assert_eq!(receipt.model, "TD-4420TN");
    assert_eq!(receipt.total_labels, 1);
    assert_eq!(receipt.encoded_bytes, job.encoded_bytes);
    assert!(receipt.final_status.can_print());
    assert_eq!(*received.lock().unwrap(), job.bytes);
}

#[tokio::test]
async fn pre_start_error_or_busy_stops_before_sending_any_print_bytes() {
    let job = sample_job("TD-4650TNWB");

    // 1) Out of paper before write -> PreStart { busy: false }, 0 bytes sent.
    let (ep_err, rec_err, sim_err) =
        spawn_fbpl_tcp_sim(|_, _| Some(frame_8b(0x45, 0x40, 0x40, 0x41)), None).await;
    let err = print_encoded_job_with(&ep_err, &job, fast_timeouts())
        .await
        .unwrap_err();
    sim_err.abort();
    assert!(rec_err.lock().unwrap().is_empty());
    match PrintFailure::find(&err).unwrap() {
        PrintFailure::PreStart { message, busy, .. } => {
            assert_eq!(message, "缺纸");
            assert!(!busy);
        }
        other => panic!("expected PreStart, got {other:?}"),
    }

    // 2) Device printing before write -> PreStart { busy: true }, 0 bytes sent.
    let (ep_busy, rec_busy, sim_busy) =
        spawn_fbpl_tcp_sim(|_, _| Some(frame_8b(0x50, 0x40, 0x40, 0x40)), None).await;
    let err_busy = print_encoded_job_with(&ep_busy, &job, fast_timeouts())
        .await
        .unwrap_err();
    sim_busy.abort();
    assert!(rec_busy.lock().unwrap().is_empty());
    match PrintFailure::find(&err_busy).unwrap() {
        PrintFailure::PreStart { message, busy, .. } => {
            assert_eq!(message, "打印中");
            assert!(*busy);
        }
        other => panic!("expected PreStart busy, got {other:?}"),
    }

    // 3) Non-network model (RJ-2035B) rejected before opening any socket.
    let opts = FbplOptions::new(FbplLabelSize::mm(48, 30), FbplMediaMode::Continuous);
    let err_net = print_job("tcp://127.0.0.1:9100", "RJ-2035B", &[b"not-used"], &opts)
        .await
        .unwrap_err();
    match PrintFailure::find(&err_net).unwrap() {
        PrintFailure::PreStart { message, busy, .. } => {
            assert_eq!(message, "该机型不支持网络打印");
            assert!(!busy);
        }
        other => panic!("expected PreStart, got {other:?}"),
    }
}

#[tokio::test]
async fn mid_print_device_error_returns_uncertain_with_observed_status() {
    let job = sample_job("TJ-4020TN");
    let (endpoint, _, sim) = spawn_fbpl_tcp_sim(
        |poll, print_bytes| {
            if print_bytes == 0 {
                return Some(frame_8b(0x40, 0x40, 0x40, 0x40));
            }
            if poll == 1 {
                Some(frame_8b(0x50, 0x40, 0x40, 0x40)) // Printing batch
            } else {
                Some(frame_8b(0x45, 0x40, 0x40, 0x62)) // Head open + Paper jam
            }
        },
        None,
    )
    .await;

    let err = print_encoded_job_with(&endpoint, &job, fast_timeouts())
        .await
        .unwrap_err();
    sim.abort();

    match PrintFailure::find(&err).unwrap() {
        PrintFailure::Uncertain {
            message,
            confirmed_pages,
            total_pages,
            observed,
            ..
        } => {
            assert_eq!(message, "打印头舱盖未关");
            assert_eq!((*confirmed_pages, *total_pages), (0, 1));
            assert_eq!(observed.as_ref().unwrap().status, "stopped");
        }
        other => panic!("expected Uncertain, got {other:?}"),
    }
}

#[tokio::test]
async fn unresponsive_and_no_activity_devices_fail_cleanly() {
    let job = sample_job("TD-4520TN");

    // 1) Completely unresponsive during pre-check -> PreStart timeout.
    let (ep_silent, rec_silent, sim_silent) = spawn_fbpl_tcp_sim(|_, _| None, None).await;
    let err_silent = print_encoded_job_with(&ep_silent, &job, fast_timeouts())
        .await
        .unwrap_err();
    sim_silent.abort();
    assert!(rec_silent.lock().unwrap().is_empty());
    assert!(matches!(
        PrintFailure::find(&err_silent),
        Some(PrintFailure::PreStart { .. })
    ));

    // 2) Unresponsive AFTER write starts -> Uncertain timeout.
    let (ep_hang, _, sim_hang) = spawn_fbpl_tcp_sim(
        |_, print_bytes| {
            if print_bytes == 0 {
                Some(frame_8b(0x40, 0x40, 0x40, 0x40))
            } else {
                None
            }
        },
        None,
    )
    .await;
    let err_hang = print_encoded_job_with(&ep_hang, &job, fast_timeouts())
        .await
        .unwrap_err();
    sim_hang.abort();
    assert!(matches!(
        PrintFailure::find(&err_hang),
        Some(PrintFailure::Uncertain { .. })
    ));

    // 3) Device always answers Normal without ever reporting activity -> Uncertain timeout.
    let (ep_idle, _, sim_idle) =
        spawn_fbpl_tcp_sim(|_, _| Some(frame_8b(0x40, 0x40, 0x40, 0x40)), None).await;
    let err_idle = print_encoded_job_with(&ep_idle, &job, fast_timeouts())
        .await
        .unwrap_err();
    sim_idle.abort();
    assert!(matches!(
        PrintFailure::find(&err_idle),
        Some(PrintFailure::Uncertain { .. })
    ));
}

#[tokio::test]
async fn read_only_tcp_and_snmp_probes_and_snmp_completion_work() {
    // 1) TCP read-only probe returns extended status + ~!T model identification when ready.
    let (ep_probe, _, sim_probe) = spawn_fbpl_tcp_sim(
        |_, _| Some(frame_8b(0x40, 0x41, 0x40, 0x40)), // Normal + Paper low warning
        Some(b"Brother TD-4650TNWB\r\n"),
    )
    .await;
    let probed = probe_tcp_with(&ep_probe, fast_timeouts()).await.unwrap();
    sim_probe.abort();
    assert_eq!(probed.source, FbplStatusSource::TcpExtended);
    assert!(probed.can_print);
    assert_eq!(probed.matched_model.as_deref(), Some("TD-4650TNWB"));
    assert_eq!(probed.consumables.paper, FbplConsumableLevel::Low);

    // 2) Loopback UDP SNMP agent answering 2435.2.6.3.3311.3, 3311.1, and hrDeviceDescr.1.
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let status_calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = status_calls.clone();
    let snmp_sim = tokio::spawn(async move {
        let mut pkt = [0_u8; 512];
        loop {
            let Ok((size, from)) = udp.recv_from(&mut pkt).await else {
                return;
            };
            let req = &pkt[..size];
            // Check trailing OID arcs inside the DER-encoded SNMP GET request.
            let answer = if req.windows(3).any(|w| w == [0x99, 0x6F, 0x03]) {
                // 3311 = 0x0CEF -> base-128 [0x99, 0x6F], followed by .3 (status)
                let idx = calls_ref.fetch_add(1, Ordering::SeqCst);
                let val: &[u8] = match idx {
                    0 => b"08", // Initial probe: Out of ribbon (hex ASCII)
                    1 => b"20", // Completion poll 1: Printing
                    _ => b"00", // Completion poll 2: Normal
                };
                snmp::tests::reply(req, val)
            } else if req.windows(3).any(|w| w == [0x99, 0x6F, 0x01]) {
                // .3311.1 (mileage = 42m as ASN.1 INTEGER)
                snmp::tests::reply_with(req, None, &[0x02, 0x01, 42])
            } else {
                // hrDeviceDescr.1
                snmp::tests::reply(req, b"Brother TJ-4020TN")
            };
            let _ = udp.send_to(&answer, from).await;
        }
    });

    let snmp_probe = probe_snmp_at(agent_addr, snmp::Patience::BRIEF)
        .await
        .unwrap();
    assert_eq!(snmp_probe.source, FbplStatusSource::Snmp);
    assert!(!snmp_probe.can_print);
    assert_eq!(snmp_probe.consumables.ribbon, FbplConsumableLevel::Empty);
    assert_eq!(snmp_probe.matched_model.as_deref(), Some("TJ-4020TN"));
    assert_eq!(snmp_probe.mileage_meters, Some(42));

    let done = poll_completion_snmp(agent_addr, fast_timeouts())
        .await
        .unwrap();
    assert!(done.is_normal());
    snmp_sim.abort();

    // 3) TCP `probe_model` and 1-byte `<ESC>!?` immediate query over loopback.
    let (ep_model, _, sim_model) = spawn_fbpl_tcp_sim(
        |_, _| Some(frame_8b(0x40, 0x40, 0x40, 0x40)),
        Some(b"TJ-4620TN\r\n"),
    )
    .await;
    let (raw_model, matched) = probe_model(&ep_model).await.unwrap();
    sim_model.abort();
    assert_eq!(raw_model, "TJ-4620TN");
    assert_eq!(matched.unwrap().name, "TJ-4620TN");

    let imm_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let imm_addr = imm_listener.local_addr().unwrap();
    let imm_sim = tokio::spawn(async move {
        let (mut sock, _) = imm_listener.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        assert_eq!(req, CMD_STATUS_IMMEDIATE);
        sock.write_all(&[0x04]).await.unwrap(); // Out of paper
    });
    let mut client = tokio::net::TcpStream::connect(imm_addr).await.unwrap();
    let imm = request_immediate_status(&mut client, Duration::from_secs(1))
        .await
        .unwrap();
    imm_sim.await.unwrap();
    assert!(imm.out_of_paper);
    assert!(!imm.can_print());
}
