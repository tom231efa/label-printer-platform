//! Regression tests for Brother PT Wi-Fi Direct status reading and completion fallback:
//! - Two-way TCP 9100 fallback with 2-frame peers (`0x06` + `0x01`, matching LAN direct)
//! - Two-way TCP 9100 fallback with 3-frame peers (`0x06` + `0x01` + `0x06`) and 3rd-frame errors
//! - Two-way TCP 9100 fallback with stale `0x00` reply frames
//! - Silent SNMP + silent TCP timeout (never falsely succeeds)
//! - Late SNMP attempt-1 replies during initial status and completion polling
//! - SNMP stuck-idle timeout (never falsely completes)

use super::mocks::{build_wifi_manager, probe_req, scan_and_find_key, sha256_hex};
use crate::wifi::{
    mock::{MockWifiAp, MockWifiDirectBackend},
    snmp::build_snmp_test_reply,
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherWifiDirectPlan, ByteRange, ErrorCode, ExpectedBrotherMedia,
    ExpectedMedia, JobDispatch, JobOutcome, TransportKind, TransportPlan, WifiSecurityKind,
};
use std::{
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
    sync::oneshot,
};

#[derive(Debug, Clone, Copy)]
enum PtSnmpMode {
    Disabled,
    /// Delays the first SNMP attempt past `snmp_timeout_ms` so its reply arrives during attempt 2,
    /// then transitions idle -> active -> idle after TCP page bytes arrive.
    LateFirstAttemptThenActiveIdle,
    /// Answers initial status and subsequent polls, but stays idle (`phase_type=0, phase_number=0`).
    StuckIdle,
}

#[derive(Debug, Clone, Copy)]
enum PtTcpMode {
    /// Accepts TCP 9100 but never sends any status bytes.
    Silent,
    /// Answers pre-start `ESC i S` with a valid 32-byte frame, then sends no completion frames.
    StatusOnlyNoCompletion,
    /// Answers `ESC i S`, then per page sends only 2 frames: `0x06 (phase=0x01)` + `0x01 (Completed)`.
    TwoFrame,
    /// Same as `TwoFrame`, preceded by a stale `0x00` reply frame after page bytes arrive.
    TwoFrameWithStale0x00,
    /// Answers `ESC i S`, then per page sends all 3 frames (`0x06 0x01`, `0x01`, `0x06 0x00`).
    ThreeFrame,
    /// Sends `0x06 0x01`, `0x01`, then `0x06 0x00` with cover-open error bit set (`err2 = 0x10`).
    ThreeFrameCoverOpenOnThird,
}

fn pt_status_frame(state_type: u8, phase_type: u8, err2: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = 0x30; // PT series
    f[4] = 0x70; // PT-P950NW
    f[8] = 0x00;
    f[9] = err2;
    f[10] = 24; // 24mm tape
    f[11] = 0x01; // laminated
    f[18] = state_type;
    f[19] = phase_type;
    f[24] = 0x01; // white tape
    f[25] = 0x08; // black text
    f
}

fn ber_octet_string(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + bytes.len());
    out.push(0x04);
    out.push(bytes.len() as u8);
    out.extend_from_slice(bytes);
    out
}

struct MockPtWifiServer {
    tcp_port: u16,
    snmp_port: u16,
    _shutdown: oneshot::Sender<()>,
}

impl MockPtWifiServer {
    async fn start(snmp_mode: PtSnmpMode, tcp_mode: PtTcpMode) -> Self {
        let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = tcp_listener.local_addr().unwrap().port();
        let udp_socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let snmp_port = udp_socket.local_addr().unwrap().port();

        let (tx, mut rx) = oneshot::channel::<()>();
        let pages_received = Arc::new(AtomicUsize::new(0));
        let snmp_active_polls_left = Arc::new(AtomicUsize::new(0));

        // UDP SNMP task
        {
            let snmp_active_polls_left = Arc::clone(&snmp_active_polls_left);
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                let mut late_cycles_done = 0usize;
                while let Ok((n, from)) = udp_socket.recv_from(&mut buf).await {
                    let req = buf[..n].to_vec();
                    match snmp_mode {
                        PtSnmpMode::Disabled => {}
                        PtSnmpMode::StuckIdle => {
                            let frame = pt_status_frame(0x00, 0x00, 0x00);
                            let reply =
                                build_snmp_test_reply(&req, None, &ber_octet_string(&frame));
                            let _ = udp_socket.send_to(&reply, from).await;
                        }
                        PtSnmpMode::LateFirstAttemptThenActiveIdle => {
                            // For the first two queries (initial pre-start + first completion poll),
                            // hold attempt 1 until attempt 2 arrives on the same UDP socket, then
                            // deliver attempt 1's late reply!
                            let reply_req = if late_cycles_done < 2 {
                                late_cycles_done += 1;
                                let _ = tokio::time::timeout(
                                    Duration::from_millis(500),
                                    udp_socket.recv_from(&mut buf),
                                )
                                .await;
                                req
                            } else {
                                req
                            };
                            let frame = if snmp_active_polls_left
                                .try_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
                                    v.checked_sub(1)
                                })
                                .is_ok()
                            {
                                pt_status_frame(0x06, 0x01, 0x00)
                            } else {
                                pt_status_frame(0x00, 0x00, 0x00)
                            };
                            let reply =
                                build_snmp_test_reply(&reply_req, None, &ber_octet_string(&frame));
                            let _ = udp_socket.send_to(&reply, from).await;
                        }
                    }
                }
            });
        }

        // TCP 9100 task
        {
            let pages_received = Arc::clone(&pages_received);
            let snmp_active_polls_left = Arc::clone(&snmp_active_polls_left);
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = &mut rx => break,
                        accepted = tcp_listener.accept() => {
                            let Ok((mut stream, _)) = accepted else { break };
                            let pages_received = Arc::clone(&pages_received);
                            let snmp_active_polls_left = Arc::clone(&snmp_active_polls_left);
                            tokio::spawn(async move {
                                let mut buf = [0u8; 4096];
                                let mut pending = Vec::new();
                                while let Ok(n) = stream.read(&mut buf).await {
                                    if n == 0 {
                                        break;
                                    }
                                    pending.extend_from_slice(&buf[..n]);

                                    // Check for `ESC i S` status inquiry (`1B 69 53`).
                                    if let Some(pos) = pending.windows(3).position(|w| w == [0x1B, 0x69, 0x53]) {
                                        pending.drain(..pos + 3);
                                        if !matches!(tcp_mode, PtTcpMode::Silent) {
                                            let idle = pt_status_frame(0x00, 0x00, 0x00);
                                            let _ = stream.write_all(&idle).await;
                                        }
                                        continue;
                                    }

                                    // Check for Brother raster page terminator (`0x1A` or `0x0C`).
                                    if let Some(end_pos) = pending.iter().position(|&b| b == 0x1A || b == 0x0C) {
                                        pending.drain(..=end_pos);
                                        pages_received.fetch_add(1, Ordering::SeqCst);
                                        if matches!(snmp_mode, PtSnmpMode::LateFirstAttemptThenActiveIdle) {
                                            snmp_active_polls_left.store(1, Ordering::SeqCst);
                                        }
                                        let mut seq = Vec::new();
                                        match tcp_mode {
                                            PtTcpMode::Silent | PtTcpMode::StatusOnlyNoCompletion => {}
                                            PtTcpMode::TwoFrame => {
                                                seq.extend_from_slice(&pt_status_frame(0x06, 0x01, 0x00));
                                                seq.extend_from_slice(&pt_status_frame(0x01, 0x00, 0x00));
                                            }
                                            PtTcpMode::TwoFrameWithStale0x00 => {
                                                seq.extend_from_slice(&pt_status_frame(0x00, 0x00, 0x00));
                                                seq.extend_from_slice(&pt_status_frame(0x06, 0x01, 0x00));
                                                seq.extend_from_slice(&pt_status_frame(0x01, 0x00, 0x00));
                                            }
                                            PtTcpMode::ThreeFrame => {
                                                seq.extend_from_slice(&pt_status_frame(0x06, 0x01, 0x00));
                                                seq.extend_from_slice(&pt_status_frame(0x01, 0x00, 0x00));
                                                seq.extend_from_slice(&pt_status_frame(0x06, 0x00, 0x00));
                                            }
                                            PtTcpMode::ThreeFrameCoverOpenOnThird => {
                                                seq.extend_from_slice(&pt_status_frame(0x06, 0x01, 0x00));
                                                seq.extend_from_slice(&pt_status_frame(0x01, 0x00, 0x00));
                                                seq.extend_from_slice(&pt_status_frame(0x06, 0x00, 0x10));
                                            }
                                        }
                                        if !seq.is_empty() {
                                            let _ = stream.write_all(&seq).await;
                                        }
                                    }
                                }
                            });
                        }
                    }
                }
            });
        }

        Self {
            tcp_port,
            snmp_port,
            _shutdown: tx,
        }
    }
}

fn pt_dispatch(
    job_id: &str,
    device_key: &str,
    pages_payload: &[&[u8]],
    snmp_timeout_ms: u64,
    status_timeout_ms: u64,
    print_timeout_ms: u64,
) -> (JobDispatch, Vec<u8>) {
    let mut payload = Vec::new();
    let mut ranges = Vec::new();
    for page in pages_payload {
        let offset = payload.len();
        payload.extend_from_slice(page);
        ranges.push(ByteRange {
            offset,
            len: page.len(),
        });
    }
    let dispatch = JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: format!("/p/{job_id}"),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: ranges.len(),
        expected_media: Some(ExpectedMedia::Brother(ExpectedBrotherMedia {
            model_code: 0x70,
            media_type: 0x01,
            media_width_code: 24,
            media_length_mm: 0,
            tape_color: 0x01,
            text_color: 0x08,
        })),
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: ranges,
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 1_500,
            snmp_timeout_ms,
            status_timeout_ms,
            write_timeout_ms: 1_500,
            print_timeout_ms,
        }),
    };
    (dispatch, payload)
}

async fn setup_pt_device(
    tag: u8,
    ssid_suffix: &str,
    srv: &MockPtWifiServer,
) -> (crate::session::DeviceManager, String) {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(
        MockWifiAp::custom(
            tag,
            &format!("DIRECT-{ssid_suffix}_PT-P950NW"),
            WifiSecurityKind::Wpa2Psk,
            Some("00000000"),
        )
        .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port)),
    );
    let mgr = build_wifi_manager(mock_wifi, hint);
    mgr.refresh_capabilities().await;
    let key = scan_and_find_key(&mgr, ssid_suffix).await;
    (mgr, key)
}

#[tokio::test]
async fn pt_wifi_direct_two_way_tcp_two_frame_peer_completes_single_and_multipage() {
    let srv = MockPtWifiServer::start(PtSnmpMode::Disabled, PtTcpMode::TwoFrame).await;
    let (mgr, key) = setup_pt_device(41, "41414", &srv).await;

    // Probe must fall back cleanly to TCP `ESC i S` when SNMP does not answer.
    let probed = mgr.probe(&probe_req(&key, false)).await;
    assert!(probed.ok, "{probed:?}");
    assert_eq!(probed.model_hint.as_deref(), Some("PT-P950NW"));

    // 1-page print (exact scenario of a 2-frame PT mock without SNMP).
    let (disp1, payload1) = pt_dispatch("job-pt-2f-1p", &key, &[b"PT-PAGE-1\x1A"], 120, 800, 1_500);
    let res1 = mgr.execute_job(&disp1, &payload1, None).await;
    assert_eq!(res1.outcome, JobOutcome::Completed, "{res1:?}");
    assert_eq!(res1.confirmed_pages, 1);

    // 2-page print over the same 2-frame TCP peer.
    let (disp2, payload2) = pt_dispatch(
        "job-pt-2f-2p",
        &key,
        &[b"PT-PAGE-1\x0C", b"PT-PAGE-2\x1A"],
        120,
        800,
        1_500,
    );
    let res2 = mgr.execute_job(&disp2, &payload2, None).await;
    assert_eq!(res2.outcome, JobOutcome::Completed, "{res2:?}");
    assert_eq!(res2.confirmed_pages, 2);
}

#[tokio::test]
async fn pt_wifi_direct_two_way_tcp_three_frame_peer_and_stale_0x00_and_third_frame_error() {
    // 1. 3-frame TCP peer succeeds cleanly.
    let srv3 = MockPtWifiServer::start(PtSnmpMode::Disabled, PtTcpMode::ThreeFrame).await;
    let (mgr3, key3) = setup_pt_device(42, "42424", &srv3).await;
    let (d3, p3) = pt_dispatch("job-pt-3f", &key3, &[b"PT-PAGE\x1A"], 120, 800, 1_500);
    let r3 = mgr3.execute_job(&d3, &p3, None).await;
    assert_eq!(r3.outcome, JobOutcome::Completed, "{r3:?}");
    assert_eq!(r3.confirmed_pages, 1);

    // 2. 3-frame TCP peer with cover-open error on 3rd frame MUST fail as DeviceErrorState.
    let srv_err =
        MockPtWifiServer::start(PtSnmpMode::Disabled, PtTcpMode::ThreeFrameCoverOpenOnThird).await;
    let (mgr_err, key_err) = setup_pt_device(43, "43434", &srv_err).await;
    let (d_err, p_err) = pt_dispatch(
        "job-pt-3f-err",
        &key_err,
        &[b"PT-PAGE\x1A"],
        120,
        800,
        1_500,
    );
    let r_err = mgr_err.execute_job(&d_err, &p_err, None).await;
    assert_eq!(r_err.outcome, JobOutcome::Uncertain, "{r_err:?}");
    assert_eq!(r_err.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(r_err.confirmed_pages, 0);

    // 3. Stale `0x00` reply frame before `0x06`/`0x01` MUST be ignored instead of failing.
    let srv_stale =
        MockPtWifiServer::start(PtSnmpMode::Disabled, PtTcpMode::TwoFrameWithStale0x00).await;
    let (mgr_stale, key_stale) = setup_pt_device(44, "44444", &srv_stale).await;
    let (d_stale, p_stale) = pt_dispatch(
        "job-pt-stale-00",
        &key_stale,
        &[b"PT-PAGE\x1A"],
        120,
        800,
        1_500,
    );
    let r_stale = mgr_stale.execute_job(&d_stale, &p_stale, None).await;
    assert_eq!(r_stale.outcome, JobOutcome::Completed, "{r_stale:?}");
    assert_eq!(r_stale.confirmed_pages, 1);
}

#[tokio::test]
async fn pt_wifi_direct_silent_snmp_and_silent_tcp_times_out_never_false_success() {
    // 1. Neither SNMP nor TCP answers `ESC i S` -> PreStartFailed(DeviceTimeout) before byte 0.
    let srv_silent = MockPtWifiServer::start(PtSnmpMode::Disabled, PtTcpMode::Silent).await;
    let (mgr_silent, key_silent) = setup_pt_device(45, "45454", &srv_silent).await;
    let (d1, p1) = pt_dispatch(
        "job-pt-silent",
        &key_silent,
        &[b"PT-PAGE\x1A"],
        100,
        250,
        500,
    );
    let r1 = mgr_silent.execute_job(&d1, &p1, None).await;
    assert_eq!(r1.outcome, JobOutcome::PreStartFailed, "{r1:?}");
    assert_eq!(r1.error_code, Some(ErrorCode::DeviceTimeout));
    assert_eq!(r1.confirmed_pages, 0);

    // 2. TCP answers `ESC i S` pre-start but never sends a completion frame -> Uncertain(DeviceTimeout).
    let srv_nocomp =
        MockPtWifiServer::start(PtSnmpMode::Disabled, PtTcpMode::StatusOnlyNoCompletion).await;
    let (mgr_nocomp, key_nocomp) = setup_pt_device(46, "46464", &srv_nocomp).await;
    let (d2, p2) = pt_dispatch(
        "job-pt-nocomp",
        &key_nocomp,
        &[b"PT-PAGE\x1A"],
        100,
        300,
        400,
    );
    let r2 = mgr_nocomp.execute_job(&d2, &p2, None).await;
    assert_eq!(r2.outcome, JobOutcome::Uncertain, "{r2:?}");
    assert_eq!(r2.error_code, Some(ErrorCode::DeviceTimeout));
    assert_eq!(r2.confirmed_pages, 0);
    assert_eq!(r2.transmitted_pages, Some(1));
}

#[tokio::test]
async fn pt_wifi_direct_snmp_late_reply_completes_and_stuck_idle_times_out() {
    // 1. SNMP attempt-1 replies arrive late during attempt 2 on initial query and polling -> Completed.
    let srv_late = MockPtWifiServer::start(
        PtSnmpMode::LateFirstAttemptThenActiveIdle,
        PtTcpMode::Silent,
    )
    .await;
    let (mgr_late, key_late) = setup_pt_device(47, "47474", &srv_late).await;
    let (d_late, p_late) = pt_dispatch(
        "job-pt-snmp-late",
        &key_late,
        &[b"PT-PAGE\x1A"],
        100,
        500,
        2_000,
    );
    let r_late = mgr_late.execute_job(&d_late, &p_late, None).await;
    assert_eq!(r_late.outcome, JobOutcome::Completed, "{r_late:?}");
    assert_eq!(r_late.confirmed_pages, 1);

    // 2. SNMP answers initial status but stays idle forever after page send -> Uncertain(DeviceTimeout).
    let srv_stuck = MockPtWifiServer::start(PtSnmpMode::StuckIdle, PtTcpMode::Silent).await;
    let (mgr_stuck, key_stuck) = setup_pt_device(48, "48484", &srv_stuck).await;
    let (d_stuck, p_stuck) = pt_dispatch(
        "job-pt-snmp-stuck",
        &key_stuck,
        &[b"PT-PAGE\x1A"],
        100,
        500,
        450,
    );
    let r_stuck = mgr_stuck.execute_job(&d_stuck, &p_stuck, None).await;
    assert_eq!(r_stuck.outcome, JobOutcome::Uncertain, "{r_stuck:?}");
    assert_eq!(r_stuck.error_code, Some(ErrorCode::DeviceTimeout));
    assert_eq!(r_stuck.confirmed_pages, 0);
    assert_eq!(r_stuck.transmitted_pages, Some(1));
}
