//! Loopback LAN printing tests for status-aware Epson encoding (`print_pages_at`).
use super::options::{CutMode, EpsonOptions, Speed, big_roll_die_cut_spec};
use super::tests::{bind_tcp_udp_pair, png, reply, status_payload};
use super::*;
use tokio::io::AsyncReadExt;

fn identity_payload(name: &[u8]) -> Vec<u8> {
    let mut info = vec![0u8; 64];
    info[..name.len()].copy_from_slice(name);
    info
}

fn big_roll_status_payload(state: u8, pages: u16, btk: u16) -> [u8; 78] {
    let mut raw = status_payload(state, pages);
    raw[3] = 7; // TW=7 -> 50 mm
    raw[4] = 151; // TR=151 -> big-roll die-cut
    raw[20] = 0x10; // TS big-roll bit
    raw[33] = 1; // BR=1
    raw[58] = 7; // BTW=7
    raw[59..61].copy_from_slice(&btk.to_be_bytes());
    raw[61] = 2; // BPS=High
    raw[62] = 0; // BO
    raw[63] = 0; // BPD=0
    raw
}

async fn run_lan_mock(
    model_name: &'static [u8],
    make_status: impl Fn(u8, u16) -> Vec<u8> + Send + 'static,
    expected_pages: u16,
    udp: UdpSocket,
) {
    let mut status_reads = 0usize;
    let mut resets = 0usize;
    loop {
        let mut packet = [0u8; 32];
        let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
        let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
        let body = match command {
            5 => identity_payload(model_name),
            2..=4 => vec![3, 0, 0],
            0x101 => {
                resets += 1;
                status_reads = 0;
                vec![]
            }
            0x100 => vec![0x10],
            1 => {
                status_reads += 1;
                if resets == 0 || status_reads == 1 {
                    make_status(0, 0)
                } else if status_reads == 2 {
                    make_status(2, 0)
                } else {
                    make_status(0, expected_pages)
                }
            }
            other => panic!("unexpected UDP command {other}"),
        };
        udp.send_to(&reply(&packet, &body), peer).await.unwrap();
        if command == 3 {
            break;
        }
    }
}

#[tokio::test]
async fn lan_ordinary_continuous_tape_sends_exact_legacy_encode_pages_bytes() {
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    let page = png(
        16,
        240,
        &[(3, 0, [0, 0, 0, 255]), (12, 239, [0, 0, 0, 255])],
    );
    let options = EpsonOptions {
        speed: Speed::Middle,
        density: 2,
        cut_mode: CutMode::EachLabel,
        half_cut: true,
        half_cut_continuous: true,
        half_cut_error_detection: true,
        mirror: true,
        ..EpsonOptions::default()
    };
    let expected = encode_pages("LW-Z5000", &[&page], 24, 1, &options)
        .unwrap()
        .groups
        .remove(0)
        .data;
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = tcp.accept().await.unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, expected);
    });
    let udp_peer = tokio::spawn(run_lan_mock(
        b"EPSON LW-Z5000",
        |state, pages| status_payload(state, pages).to_vec(),
        1,
        udp,
    ));
    print_pages_at(target, "LW-Z5000", &[&page], 24, 1, &options, None)
        .await
        .unwrap();
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();
}

#[tokio::test]
async fn lan_big_roll_die_cut_sends_shifted_592_dot_wire_and_alignment_frame() {
    for (btk, cut_mode, w_off, l_off) in [
        (100u16, CutMode::AfterJob, 2i8, -3i8),
        (104u16, CutMode::EachLabel, -1i8, 4i8),
    ] {
        let spec = big_roll_die_cut_spec(btk).unwrap();
        let page = png(
            spec.fixed_length_dots,
            spec.printable_height,
            &[
                (1, 0, [0, 0, 0, 255]),
                (10, spec.printable_height - 1, [0, 0, 0, 255]),
            ],
        );
        let options = EpsonOptions {
            cut_mode,
            die_cut_width_offset: w_off,
            die_cut_length_offset: l_off,
            ..EpsonOptions::default()
        };
        let status = parse_status("LW-Z5000", &big_roll_status_payload(0, 0, btk)).unwrap();
        let expected = encode_pages_with_status("LW-Z5000", &[&page], 50, 1, &options, &status)
            .unwrap()
            .groups
            .remove(0)
            .data;
        // Sanity check: wire carries 592-dot scanlines and `l` alignment frame.
        assert!(expected.windows(8).any(|w| {
            w == [
                0x1b,
                b'.',
                0,
                0,
                0,
                1,
                (spec.wire_height & 0xff) as u8,
                (spec.wire_height >> 8) as u8,
            ]
        }));
        let align_frame = frames::encode_die_cut_alignment(w_off, l_off).unwrap();
        assert!(
            expected
                .windows(align_frame.len())
                .any(|w| w == align_frame)
        );

        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            let mut data = Vec::new();
            stream.read_to_end(&mut data).await.unwrap();
            assert_eq!(data, expected, "BTK={btk}");
        });
        let udp_peer = tokio::spawn(run_lan_mock(
            b"EPSON LW-Z5000",
            move |state, pages| big_roll_status_payload(state, pages, btk).to_vec(),
            1,
            udp,
        ));
        print_pages_at(target, "LW-Z5000", &[&page], 50, 1, &options, Some(&status))
            .await
            .unwrap();
        tcp_peer.await.unwrap();
        udp_peer.await.unwrap();
    }
}

#[tokio::test]
async fn lan_self_laminating_masks_clear_zone_from_device_status_without_expected_media_type() {
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    // Mark one pixel in the printable white band (y=2) and one in the clear zone (y=230).
    let page = png(16, 240, &[(4, 2, [0, 0, 0, 255]), (4, 230, [0, 0, 0, 255])]);
    let options = EpsonOptions::default();
    assert!(options.expected_media_type.is_none());
    let mut raw_tr16 = status_payload(0, 0);
    raw_tr16[4] = 16; // TR=16 self-laminating cable wrap
    let status = parse_status("LW-Z5000", &raw_tr16).unwrap();
    let expected = encode_pages_with_status("LW-Z5000", &[&page], 24, 1, &options, &status)
        .unwrap()
        .groups
        .remove(0)
        .data;
    let unmasked = encode_pages("LW-Z5000", &[&page], 24, 1, &options)
        .unwrap()
        .groups
        .remove(0)
        .data;
    assert_ne!(
        expected, unmasked,
        "TR=16 clear-zone pixel must be zeroed compared to TR=0"
    );

    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = tcp.accept().await.unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, expected);
    });
    let udp_peer = tokio::spawn(run_lan_mock(
        b"EPSON LW-Z5000",
        |state, pages| {
            let mut raw = status_payload(state, pages);
            raw[4] = 16;
            raw.to_vec()
        },
        1,
        udp,
    ));
    print_pages_at(target, "LW-Z5000", &[&page], 24, 1, &options, None)
        .await
        .unwrap();
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();
}
