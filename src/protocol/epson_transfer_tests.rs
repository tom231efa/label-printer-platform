use super::super::{
    parse_status,
    tests::{bind_tcp_udp_pair, encode_pages, png, reply, status_payload},
};
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::io::AsyncReadExt;

#[derive(Clone)]
struct ManualClock(Arc<Mutex<Instant>>);

impl ManualClock {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }
}

impl TransferClock for ManualClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }

    async fn sleep_until(&self, deadline: Instant) {
        let mut now = self.0.lock().unwrap();
        if deadline > *now {
            *now = deadline;
        }
    }
}

#[test]
fn short_motion_capture_window_expires_and_byte_budget_never_bypasses_time_gate() {
    let now = Instant::now();
    let mut cadence = Cadence::new(now);
    assert!(cadence.after_write(8192, false, now));
    cadence.queried(now);
    assert_eq!(cadence.minimum(false, now), START_SAMPLE);
    assert_eq!(cadence.minimum(true, now), STEADY_SAMPLE);
    for _ in 0..7 {
        assert!(!cadence.after_write(8192, false, now));
    }
    assert!(cadence.after_write(8192, false, now));
    assert_eq!(cadence.minimum(true, now), STEADY_SAMPLE);
    assert_eq!(cadence.minimum(false, now + START_WINDOW), STEADY_SAMPLE);
    cadence.queried(now + Duration::from_millis(950));
    assert_eq!(
        cadence.minimum(false, now + Duration::from_millis(950)),
        STEADY_SAMPLE
    );
}

#[tokio::test]
async fn failed_release_keeps_all_acknowledged_pages() {
    let (listener, udp, target) = bind_tcp_udp_pair().await;
    let tcp = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await.unwrap();
        assert!(!bytes.is_empty());
    });
    let agent = tokio::spawn(async move {
        let mut reads = 0;
        loop {
            let mut packet = [0; 32];
            let (_, peer) = timeout(Duration::from_secs(10), udp.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let body = match command {
                5 => {
                    let mut info = vec![0; 64];
                    info[..8].copy_from_slice(b"LW-Z5000");
                    info
                }
                2 | 4 => vec![3, 0, 0],
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    reads += 1;
                    match reads {
                        1..=3 => status_payload(0, 0),
                        4 => status_payload(2, 0),
                        _ => status_payload(0, 2),
                    }
                    .to_vec()
                }
                3 => vec![3, 1, 0],
                _ => panic!("unexpected command"),
            };
            udp.send_to(&reply(&packet, &body), peer).await.unwrap();
            if command == 3 {
                break;
            }
        }
    });
    let page = png(16, 240, &[]);
    let error = super::super::print_pages_at(
        target,
        "LW-Z5000",
        &[&page, &page],
        24,
        1,
        &EpsonOptions::default(),
        None,
    )
    .await
    .unwrap_err();
    agent.await.unwrap();
    tcp.await.unwrap();
    assert!(matches!(
        PrintFailure::find(&error),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 2,
            total_pages: 2,
            ..
        })
    ));
}

#[tokio::test]
async fn fast_large_transfer_uses_fewer_status_requests_with_a_hard_steady_spacing() {
    let (listener, udp, target) = bind_tcp_udp_pair().await;
    let payload = png(2200, 240, &[]);
    let options = EpsonOptions::default();
    let plan = encode_pages(&[&payload], 24, 1, &options).unwrap();
    let group = &plan.groups[0];
    let length = group.data.len();
    let received = Arc::new(AtomicUsize::new(0));
    let tcp_count = received.clone();
    let clock = ManualClock::new();
    let peer_clock = clock.clone();
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut chunk = [0_u8; 8192];
        loop {
            let n = stream.read(&mut chunk).await.unwrap();
            if n == 0 {
                break;
            }
            tcp_count.fetch_add(n, Ordering::SeqCst);
        }
    });
    let udp_peer = tokio::spawn(async move {
        let mut requests = Vec::new();
        loop {
            let mut packet = [0_u8; 32];
            let (_, peer) = timeout(Duration::from_secs(10), udp.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(u32::from_be_bytes(packet[16..20].try_into().unwrap()), 1);
            requests.push(peer_clock.now());
            let done = requests.len() > 1 && received.load(Ordering::SeqCst) == length;
            let status = if done {
                status_payload(0, 1)
            } else {
                status_payload(2, 0)
            };
            udp.send_to(&reply(&packet, &status), peer).await.unwrap();
            if done {
                break;
            }
        }
        assert!(requests.len() <= 4, "not one UDP query per 8 KiB");
        assert!(requests.len() < length.div_ceil(8192));
        for pair in requests.windows(2) {
            assert!(pair[1] - pair[0] >= STEADY_SAMPLE);
        }
        requests.len()
    });
    let session = Session::open(target).await.unwrap();
    let mut tcp = TcpStream::connect(target).await.unwrap();
    let media = parse_status("LW-Z5000", &status_payload(0, 0)).unwrap();
    send_group_with_clock(&clock, &session, &mut tcp, group, &options, &media, 0, 0, 1)
        .await
        .unwrap();
    drop(tcp);
    assert_eq!(udp_peer.await.unwrap(), 3);
    tcp_peer.await.unwrap();
}

#[tokio::test]
async fn an_error_on_first_sample_stops_before_more_raster_and_never_retries() {
    let (listener, udp, target) = bind_tcp_udp_pair().await;
    let payload = png(2200, 240, &[]);
    let options = EpsonOptions::default();
    let plan = encode_pages(&[&payload], 24, 1, &options).unwrap();
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await.unwrap();
        assert_eq!(bytes.len(), 8192);
    });
    let udp_peer = tokio::spawn(async move {
        let mut packet = [0_u8; 32];
        let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
        let mut status = status_payload(2, 0);
        status[2] = 33;
        udp.send_to(&reply(&packet, &status), peer).await.unwrap();
        assert!(
            timeout(Duration::from_millis(150), udp.recv_from(&mut packet))
                .await
                .is_err()
        );
    });
    let session = Session::open(target).await.unwrap();
    let mut tcp = TcpStream::connect(target).await.unwrap();
    let media = parse_status("LW-Z5000", &status_payload(0, 0)).unwrap();
    assert!(
        send_group(
            &session,
            &mut tcp,
            &plan.groups[0],
            &options,
            &media,
            0,
            0,
            1
        )
        .await
        .is_err()
    );
    drop(tcp);
    udp_peer.await.unwrap();
    tcp_peer.await.unwrap();
}

fn observed(completion: &mut Completion, state: u8, pages: u16) -> Result<bool> {
    completion.observe(&parse_status("LW-Z5000", &status_payload(state, pages)).unwrap())
}

#[test]
fn pages_are_counted_from_the_reading_taken_before_the_group_was_sent() {
    // The device still shows the page of the previous job; only pages on top of it belong to this group.
    let mut completion = Completion::new(1, 1);
    for (state, pages) in [(0, 1), (2, 1), (0, 1)] {
        assert!(!observed(&mut completion, state, pages).unwrap());
    }
    assert!(observed(&mut completion, 0, 2).unwrap());
    assert!(observed(&mut completion, 0, 3).is_err());

    let mut completion = Completion::new(2, 5);
    for (state, pages) in [(2, 5), (2, 6), (0, 6)] {
        assert!(!observed(&mut completion, state, pages).unwrap());
    }
    assert!(observed(&mut completion, 0, 7).unwrap());
    assert!(observed(&mut completion, 0, 6).is_err());
}

#[test]
fn a_counter_that_restarts_with_the_job_is_followed_once_and_never_guessed() {
    let mut completion = Completion::new(3, 5);
    for (state, pages) in [(3, 5), (2, 0), (2, 1), (2, 2)] {
        assert!(!observed(&mut completion, state, pages).unwrap());
    }
    assert!(observed(&mut completion, 0, 3).unwrap());

    // A second fall, or a fall after pages were already counted, cannot be correlated.
    let mut completion = Completion::new(3, 5);
    assert!(!observed(&mut completion, 2, 1).unwrap());
    assert!(observed(&mut completion, 2, 0).is_err());
    let mut completion = Completion::new(3, 5);
    assert!(!observed(&mut completion, 2, 6).unwrap());
    assert!(observed(&mut completion, 2, 2).is_err());

    // An unchanged reading is zero pages, even after motion: a restart that was not seen is not assumed.
    let mut completion = Completion::new(1, 1);
    assert!(!observed(&mut completion, 2, 1).unwrap());
    assert!(!observed(&mut completion, 0, 1).unwrap());
}

#[tokio::test]
async fn a_group_completes_on_a_device_whose_counter_survives_initialization() {
    let (listener, udp, target) = bind_tcp_udp_pair().await;
    let payload = png(16, 240, &[]);
    let options = EpsonOptions::default();
    let plan = encode_pages(&[&payload], 24, 1, &options).unwrap();
    let group = &plan.groups[0];
    let expected = group.data.clone();
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, expected);
    });
    let udp_peer = tokio::spawn(async move {
        let mut status_reads = 0;
        loop {
            let mut packet = [0_u8; 32];
            let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
            let body = match u32::from_be_bytes(packet[16..20].try_into().unwrap()) {
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    status_reads += 1;
                    // Idle with the earlier job's count, printing, then idle with one page more.
                    match status_reads {
                        1 => status_payload(0, 7),
                        2 => status_payload(2, 7),
                        _ => status_payload(0, 8),
                    }
                    .to_vec()
                }
                _ => panic!("Unexpected command"),
            };
            udp.send_to(&reply(&packet, &body), peer).await.unwrap();
            if status_reads == 3 {
                break;
            }
        }
    });
    let session = Session::open(target).await.unwrap();
    let mut tcp = TcpStream::connect(target).await.unwrap();
    let media = parse_status("LW-Z5000", &status_payload(0, 0)).unwrap();
    let baseline = initialize_group(&session, 24, &options, &media)
        .await
        .unwrap();
    assert_eq!(baseline, 7);
    send_group(&session, &mut tcp, group, &options, &media, baseline, 0, 1)
        .await
        .unwrap();
    drop(tcp);
    udp_peer.await.unwrap();
    tcp_peer.await.unwrap();
}
