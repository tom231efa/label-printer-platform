use super::super::{
    IO_TIMEOUT,
    options::UNREADABLE_LIMITS,
    tests::{bind_tcp_udp_pair, reply, status_payload},
};
use super::*;
use std::net::Ipv4Addr;
use tokio::{io::AsyncReadExt, net::UdpSocket};

fn identity(name: &[u8]) -> Vec<u8> {
    let mut info = vec![0; 64];
    info[..name.len()].copy_from_slice(name);
    info
}

fn short_status(state: u8, width_code: u8, media_type: u8) -> [u8; 20] {
    let mut value = [0; 20];
    value[0] = 20;
    value[1] = state;
    value[3] = width_code;
    value[4] = media_type;
    value
}

#[tokio::test]
async fn tape_feed_and_feed_and_cut_follow_sdk_sequence_without_job_prefix() {
    for (cut, expected_bytes, motion_state) in [
        (false, OPERATION_SEND.as_slice(), 1_u8),
        (true, OPERATION_SEND_AND_CUT.as_slice(), 4_u8),
    ] {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let expected = expected_bytes.to_vec();
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            let mut data = Vec::new();
            stream.read_to_end(&mut data).await.unwrap();
            assert_eq!(data, expected);
        });
        let udp_peer = tokio::spawn(async move {
            let mut seen = Vec::new();
            let mut status_reads = 0;
            loop {
                let mut packet = [0; 32];
                let (_, peer) = timeout(IO_TIMEOUT, udp.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                seen.push(command);
                let payload = match command {
                    5 => identity(b"EPSON LW-Z5000"),
                    2..=4 => vec![3, 0, 0],
                    0x101 => vec![],
                    0x100 => vec![0x10],
                    1 => {
                        status_reads += 1;
                        match status_reads {
                            1..=3 => status_payload(0, 2),
                            4 => status_payload(motion_state, 2),
                            _ => status_payload(0, 2),
                        }
                        .to_vec()
                    }
                    _ => panic!("unexpected command {command}"),
                };
                udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
                if command == 3 {
                    break;
                }
            }
            assert_eq!(seen, [5, 1, 2, 4, 1, 0x101, 0x100, 1, 1, 1, 3]);
        });
        let outcome = tape_feed_at(target, "LW-Z5000", cut).await.unwrap();
        assert_eq!(outcome.status.status, 0);
        assert_eq!(outcome.status.model, "LW-Z5000");
        tcp_peer.await.unwrap();
        udp_peer.await.unwrap();
    }
}

#[tokio::test]
async fn busy_device_or_refused_ownership_aborts_before_tcp() {
    // Refused reservation (UDP 2 -> busy).
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    let server = tokio::spawn(async move {
        let mut commands = Vec::new();
        for _ in 0..3 {
            let mut packet = [0; 32];
            let (_, peer) = timeout(IO_TIMEOUT, udp.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            commands.push(command);
            let payload = match command {
                5 => identity(b"EPSON LW-Z5000"),
                1 => status_payload(0, 0).to_vec(),
                2 => vec![3, 1, 0],
                _ => panic!("unexpected command {command}"),
            };
            udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
        }
        assert_eq!(commands, [5, 1, 2]);
        let mut extra = [0; 32];
        assert!(
            timeout(Duration::from_millis(80), udp.recv_from(&mut extra))
                .await
                .is_err()
        );
    });
    let err = tape_feed_at(target, "LW-Z5000", false).await.unwrap_err();
    assert!(matches!(err, FeedError::Device(_)), "{err}");
    assert!(
        timeout(Duration::from_millis(80), tcp.accept())
            .await
            .is_err()
    );
    server.await.unwrap();

    // Device already busy (ST == 2): refused before ownership request.
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    let server = tokio::spawn(async move {
        let mut commands = Vec::new();
        for _ in 0..2 {
            let mut packet = [0; 32];
            let (_, peer) = timeout(IO_TIMEOUT, udp.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            commands.push(command);
            let payload = match command {
                5 => identity(b"EPSON LW-Z5000"),
                1 => status_payload(2, 0).to_vec(),
                _ => panic!("unexpected command {command}"),
            };
            udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
        }
        assert_eq!(commands, [5, 1]);
    });
    let err = tape_feed_at(target, "LW-Z5000", false).await.unwrap_err();
    assert!(matches!(err, FeedError::Device(_)), "{err}");
    assert!(
        timeout(Duration::from_millis(80), tcp.accept())
            .await
            .is_err()
    );
    server.await.unwrap();
}

#[tokio::test]
async fn cut_prohibited_media_refuses_feed_and_cut_before_reservation_but_allows_plain_feed() {
    let cases: [(&str, [u8; 78]); 4] = [
        ("T8O 0x20", {
            let mut s = status_payload(0, 0);
            s[22] = 0x20;
            s
        }),
        ("Ribbon TR=146", {
            let mut s = status_payload(0, 0);
            s[3] = 3;
            s[4] = 146;
            s
        }),
        ("Iron TR=150", {
            let mut s = status_payload(0, 0);
            s[3] = 3;
            s[4] = 150;
            s
        }),
        ("Magnet TS=0x20", {
            let mut s = status_payload(0, 0);
            s[20] = 0x20;
            s
        }),
    ];
    for (label, data) in cases {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let server = tokio::spawn(async move {
            let mut commands = Vec::new();
            for _ in 0..2 {
                let mut packet = [0; 32];
                let (_, peer) = timeout(IO_TIMEOUT, udp.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                commands.push(command);
                let payload = if command == 5 {
                    identity(b"EPSON LW-Z5000")
                } else {
                    data.to_vec()
                };
                udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            }
            assert_eq!(commands, [5, 1]);
            let mut extra = [0; 32];
            assert!(
                timeout(Duration::from_millis(80), udp.recv_from(&mut extra))
                    .await
                    .is_err(),
                "{label}: must not reserve after cut refusal"
            );
        });
        let err = tape_feed_at(target, "LW-Z5000", true).await.unwrap_err();
        assert!(matches!(err, FeedError::CutProhibited(_)), "{label}: {err}");
        assert!(
            timeout(Duration::from_millis(80), tcp.accept())
                .await
                .is_err(),
            "{label}: no TCP connection may open"
        );
        server.await.unwrap();
    }

    // Plain feed (cut = false) still works on T8O 0x20 media.
    let mut no_cut_status = status_payload(0, 0);
    no_cut_status[22] = 0x20;
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = tcp.accept().await.unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, OPERATION_SEND);
    });
    let udp_peer = tokio::spawn(async move {
        let mut reads = 0;
        loop {
            let mut packet = [0; 32];
            let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let payload = match command {
                5 => identity(b"EPSON LW-Z5000"),
                2..=4 => vec![3, 0, 0],
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    reads += 1;
                    let mut s = no_cut_status;
                    s[1] = if reads == 4 { 1 } else { 0 };
                    s.to_vec()
                }
                _ => panic!("unexpected command {command}"),
            };
            udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            if command == 3 {
                break;
            }
        }
    });
    tape_feed_at(target, "LW-Z5000", false).await.unwrap();
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();
}

#[tokio::test]
async fn level_3_twenty_byte_status_feeds_and_refuses_magnet_cut() {
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = tcp.accept().await.unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, OPERATION_SEND);
    });
    let udp_peer = tokio::spawn(async move {
        let mut reads = 0;
        loop {
            let mut packet = [0; 32];
            let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let payload = match command {
                5 => identity(b"LW-1000P"),
                2..=4 => vec![3, 0, 0],
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    reads += 1;
                    short_status(if reads == 4 { 1 } else { 0 }, 5, 0).to_vec()
                }
                _ => panic!("unexpected command {command}"),
            };
            udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            if command == 3 {
                break;
            }
        }
    });
    let outcome = tape_feed_at(target, "LW-1000P", false).await.unwrap();
    assert!(outcome.warnings.iter().any(|w| w == UNREADABLE_LIMITS));
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();

    // Magnet TR=147 on Level 3 refuses feed-and-cut even without TS byte.
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let target = udp.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let mut packet = [0; 32];
            let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let payload = if command == 5 {
                identity(b"LW-1000P")
            } else {
                short_status(0, 5, 147).to_vec()
            };
            udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
        }
    });
    let err = tape_feed_at(target, "LW-1000P", true).await.unwrap_err();
    assert!(matches!(err, FeedError::CutProhibited(_)), "{err}");
    server.await.unwrap();
}
