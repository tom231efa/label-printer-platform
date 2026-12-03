use super::options::{CutMode, EpsonOptions, Speed};
use super::*;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use tokio::io::AsyncReadExt;

#[path = "test_ports.rs"]
mod test_ports;
pub(super) use test_ports::bind_tcp_udp_pair;

// The cases of this file pin the device-proven LW-Z5000; other models: epson_models_tests.rs.
const MODEL: &str = "LW-Z5000";
const MAX_LENGTH_DOTS: u32 = 11_811; // 1000 mm at 300 dpi.

pub(super) fn encode_png(payload: &[u8], tape_width_mm: u8) -> Result<Vec<u8>> {
    super::encode_png(MODEL, payload, tape_width_mm)
}

pub(super) fn encode_pages(
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
) -> Result<EncodedJob> {
    super::encode_pages(MODEL, pages, tape_width_mm, copies, options)
}

pub(super) fn png(width: u32, height: u32, marks: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
    let mut image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    for &(x, y, pixel) in marks {
        image.put_pixel(x, y, Rgba(pixel));
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

// Synthesized fixture: no device IP, configured name, cartridge serial or captured identifiers.
pub(super) fn status_payload(state: u8, pages: u16) -> [u8; 78] {
    let mut value = [0; 78];
    value[0] = 78;
    value[1] = state;
    value[3] = 5; // SDK TW=5 -> 24 mm.
    value[12..14].copy_from_slice(&pages.to_be_bytes());
    value[25..29].copy_from_slice(&31000_u32.to_be_bytes());
    value[31] = 1;
    value
}

pub(super) fn reply(request: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut result = request.to_vec();
    result[..4].copy_from_slice(b"tprt");
    result[20..24].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    result.extend_from_slice(payload);
    result
}

#[test]
fn packet_matches_official_tprt_layout_and_rejects_unrelated_responses() {
    let id = [192, 0, 2, 10, 0, 1, 2, 3]; // Documentation-only address, not the device.
    let packet = request(1, id);
    assert_eq!(
        &packet[..24],
        b"TPRT\0\0\0\0\0\0\0\x01\0\0\0\x20\0\0\0\x01\0\0\0\0"
    );
    assert_eq!(&packet[24..], &id);
    let good = reply(&packet, &status_payload(0, 0));
    assert_eq!(response(&good, 1, &id, 78).unwrap().len(), 78);
    for index in [0, 7, 11, 15, 19, 23, 24, 31] {
        let mut invalid = good.clone();
        invalid[index] ^= 1;
        assert!(
            response(&invalid, 1, &id, 78).is_err(),
            "accepted mutation at {index}"
        );
    }
    assert!(response(&good[..109], 1, &id, 78).is_err());
    assert!(response(&good, 5, &id, 78).is_err());
}

#[test]
fn exact_model_status_width_and_unknown_media_are_bounded() {
    let mut bytes = status_payload(0, 0);
    let status = parse_status("LW-Z5000", &bytes).unwrap();
    assert_eq!(status.media_width_mm, Some(24));
    assert_eq!(status.media_type_name, "常规标签带");
    assert_eq!(status.classification(), "ready");
    assert_eq!(status.receive_buffer_bytes, 31000);
    status.validate_ready(24).unwrap();
    assert!(status.validate_ready(12).is_err());
    for code in [64, 81, 82, 84, 96, 144, 151, 255] {
        bytes[4] = code;
        let st = parse_status("LW-Z5000", &bytes).unwrap();
        assert!(st.validate_ready(24).is_err(), "{code}");
    }
    for code in [16, 17, 80, 83, 112, 118, 128, 145, 148, 149] {
        bytes[4] = code;
        let st = parse_status("LW-Z5000", &bytes).unwrap();
        st.validate_ready(24).unwrap();
    }
    bytes[4] = 255;
    assert!(
        !parse_status("LW-Z5000", &bytes)
            .unwrap()
            .warnings
            .is_empty()
    );
    bytes[4] = 0;
    bytes[33] = 1;
    assert!(
        parse_status("LW-Z5000", &bytes)
            .unwrap()
            .validate_ready(24)
            .is_err()
    );
    bytes[33] = 0;
    bytes[3] = 0xff;
    assert_eq!(
        parse_status("LW-Z5000", &bytes).unwrap().classification(),
        "stopped"
    );
    assert!(parse_status("LW-Z5000", &bytes[..77]).is_err());
}

#[test]
fn errors_and_states_never_claim_ready() {
    for state in [1, 2, 3, 4, 5, 6, 16, 17, 18, 19, 72, 73, 74, 75] {
        assert_eq!(
            parse_status("LW-Z5000", &status_payload(state, 0))
                .unwrap()
                .classification(),
            "busy"
        );
    }
    for state in [32, 34, 255] {
        assert_eq!(
            parse_status("LW-Z5000", &status_payload(state, 0))
                .unwrap()
                .classification(),
            "stopped"
        );
    }
    let mut bytes = status_payload(0, 0);
    bytes[2] = 33; // CoverOpen, official enum.
    assert_eq!(
        parse_status("LW-Z5000", &bytes).unwrap().classification(),
        "stopped"
    );
}

#[test]
fn documented_geometry_and_png_resource_limits() {
    for (width, dots) in [
        (4, 36),
        (6, 60),
        (9, 90),
        (12, 120),
        (18, 180),
        (24, 240),
        (36, 361),
        (50, 566),
    ] {
        assert_eq!(
            printable_height(profile(MODEL).unwrap(), width).unwrap(),
            dots
        );
    }
    assert_eq!(max_length_dots(profile(MODEL).unwrap()), MAX_LENGTH_DOTS);
    assert!(encode_png(&png(10, 239, &[]), 24).is_err());
    assert!(encode_png(&png(10, 240, &[]), 100).is_err());
    assert!(encode_png(&png(MAX_LENGTH_DOTS + 1, 36, &[]), 4).is_err());
    assert!(encode_png(&vec![0; MAX_PNG_BYTES + 1], 24).is_err());
    let mut animated = png(10, 240, &[]);
    animated.splice(8..8, [0, 0, 0, 0, b'a', b'c', b'T', b'L', 0, 0, 0, 0]);
    assert!(encode_png(&animated, 24).is_err());
}

#[test]
fn raster_matches_sdk_command_checksum_rotation_and_msb_order() {
    let image = png(
        2,
        240,
        &[
            (0, 239, [0, 0, 0, 255]),
            (0, 232, [0, 0, 0, 255]),
            (1, 0, [0, 0, 0, 255]),
            (1, 239, [0, 0, 0, 0]),
        ],
    );
    let encoded = encode_png(&image, 24).unwrap();
    assert_eq!(&encoded[..16], JOB_PREFIX);
    assert_eq!(&encoded[16..26], b"\x1b{\x07C\x01\x01\x01\x01G}");
    assert_eq!(&encoded[26..40], b"\x1b{\x04Y\0Y}\x1b{\x04v\0v}");
    assert_eq!(&encoded[40..47], b"\x1b{\x04D\x05I}");
    assert_eq!(&encoded[53..63], b"\x1b{\x07L\x02\0\0\0N}");
    assert_eq!(&encoded[100..108], &[0x1b, b'.', 0, 0, 0, 1, 240, 0]);
    assert_eq!(encoded[108], 0x81); // Original bottom edge becomes first dot.
    assert_eq!(encoded[108 + 30 + 8 + 29], 0x01); // Original top edge becomes last dot.
    assert_eq!(encoded[108 + 30 + 8], 0); // Fully transparent black stays white.
    assert_eq!(&encoded[encoded.len() - 7..], b"\x0c\x1b{\x03@@}");
    assert_eq!(encoded.len(), 100 + 2 * (8 + 30) + 7);
}

#[test]
fn idle_and_prior_page_counts_are_not_current_job_completion() {
    let mut completion = Completion::default();
    for (state, pages) in [(0, 0), (0, 1), (3, 0), (5, 1)] {
        assert!(
            !completion
                .observe(&parse_status("LW-Z5000", &status_payload(state, pages)).unwrap())
                .unwrap()
        );
    }
    assert!(
        !completion
            .observe(&parse_status("LW-Z5000", &status_payload(2, 0)).unwrap())
            .unwrap()
    );
    assert!(
        !completion
            .observe(&parse_status("LW-Z5000", &status_payload(0, 0)).unwrap())
            .unwrap()
    );
    assert!(
        completion
            .observe(&parse_status("LW-Z5000", &status_payload(0, 1)).unwrap())
            .unwrap()
    );
    let mut error = status_payload(0, 1);
    error[14] = 66;
    assert!(
        completion
            .observe(&parse_status("LW-Z5000", &error).unwrap())
            .is_err()
    );
}

#[test]
fn strict_endpoint_does_not_guess_ports_or_resolve_hosts() {
    assert!(address("tcp://192.0.2.1:9100").is_ok());
    for url in [
        "http://192.0.2.1:9100",
        "tcp://192.0.2.1:9101",
        "tcp://printer:9100",
        "tcp://[::1]:9100",
        "tcp://user@192.0.2.1:9100",
        "tcp://192.0.2.1:9100/path",
    ] {
        assert!(address(url).is_err(), "accepted {url}");
    }
}

#[tokio::test]
async fn loopback_transport_reserves_checks_sends_and_observes_motion_to_idle() {
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    let payload = png(16, 240, &[]);
    let settings = EpsonOptions::default();
    let encoded = encode_pages(&[&payload], 24, 1, &settings).unwrap();
    let expected = encoded.groups[0].data.clone();
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = tcp.accept().await.unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, expected);
    });
    let udp_peer = tokio::spawn(async move {
        let mut seen = Vec::new();
        let mut statuses = 0;
        loop {
            let mut packet = [0; 32];
            let (n, peer) = udp.recv_from(&mut packet).await.unwrap();
            assert_eq!(n, 32);
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            seen.push(command);
            let payload = match command {
                2..=4 => vec![3, 0, 0],
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    statuses += 1;
                    match statuses {
                        1 | 2 => status_payload(0, 0),
                        3 => status_payload(2, 0),
                        _ => status_payload(0, 1),
                    }
                    .to_vec()
                }
                _ => panic!("unexpected mutation or query {command}"),
            };
            udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            if command == 3 {
                break;
            }
        }
        assert_eq!(seen, [2, 4, 1, 0x101, 0x100, 1, 1, 1, 3]);
    });
    let session = Session::open(target).await.unwrap();
    session.ownership(2).await.unwrap();
    print_owned(
        &session,
        &encoded,
        24,
        &settings,
        &parse_status("LW-Z5000", &status_payload(0, 0)).unwrap(),
    )
    .await
    .unwrap();
    session.ownership(3).await.unwrap();
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();
}

#[tokio::test]
async fn refused_reservation_is_not_retried() {
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let session = Session::open(udp.local_addr().unwrap()).await.unwrap();
    let peer = tokio::spawn(async move {
        let mut packet = [0; 32];
        let (_, address) = udp.recv_from(&mut packet).await.unwrap();
        udp.send_to(&reply(&packet, &[3, 1, 0]), address)
            .await
            .unwrap();
        assert!(
            timeout(Duration::from_millis(100), udp.recv_from(&mut packet))
                .await
                .is_err()
        );
    });
    assert!(session.ownership(2).await.is_err());
    peer.await.unwrap();
}

#[test]
fn advanced_cut_speed_density_and_continuous_halfcut_have_exact_sdk_bytes() {
    let payload = png(12, 240, &[]);
    for (cut, half, expected) in [
        (CutMode::EachLabel, false, [1, 1, 1, 1]),
        (CutMode::EachLabel, true, [2, 2, 1, 1]),
        (CutMode::AfterJob, false, [1, 0, 1, 1]),
        (CutMode::AfterJob, true, [2, 0, 1, 1]),
        (CutMode::None, false, [0, 0, 0, 0]),
    ] {
        let options = EpsonOptions {
            cut_mode: cut,
            half_cut: half,
            ..EpsonOptions::default()
        };
        let plan = encode_pages(&[&payload], 24, 1, &options).unwrap();
        assert_eq!(&plan.groups[0].data[20..24], &expected);
    }
    for density in -5..=5 {
        for speed in [Speed::High, Speed::Middle, Speed::Low] {
            let options = EpsonOptions {
                density,
                speed,
                ..EpsonOptions::default()
            };
            let plan = encode_pages(&[&payload], 24, 1, &options).unwrap();
            assert_eq!(plan.groups[0].data[44], (density + 5) as u8);
            assert_eq!(plan.groups[0].data[82], speed.wire_value());
        }
    }
    let options = EpsonOptions {
        half_cut: true,
        half_cut_continuous: true,
        ..EpsonOptions::default()
    };
    let plan = encode_pages(&[&payload], 24, 1, &options).unwrap();
    assert_eq!(&plan.groups[0].data[67..69], &[12, 0]);
    assert_eq!(plan.groups[0].data[89], 1);
}

#[test]
fn page_order_copies_group_boundaries_and_last_short_group_are_real() {
    let a = png(3, 240, &[(0, 239, [0, 0, 0, 255])]);
    let b = png(5, 240, &[(4, 239, [0, 0, 0, 255])]);
    let options = EpsonOptions {
        cut_mode: CutMode::AfterJob,
        ..EpsonOptions::default()
    };
    let plan = encode_pages(&[&a, &b], 24, 2, &options).unwrap();
    assert_eq!(plan.total_pages, 4);
    assert_eq!(plan.groups.len(), 1);
    assert_eq!(plan.groups[0].page_indices, [0, 1, 0, 1]);
    assert_eq!(plan.groups[0].expected_pages, 4);
    assert_eq!(plan.cut_after, [false, false, false, true]);
    assert_eq!(plan.half_cut_after, [Some(false); 4]);
    let mut options = EpsonOptions {
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(3),
        ..EpsonOptions::default()
    };
    let plan = encode_pages(&[&a, &b], 24, 2, &options).unwrap();
    assert_eq!(
        plan.groups
            .iter()
            .map(|g| g.expected_pages)
            .collect::<Vec<_>>(),
        [3, 1]
    );
    assert_eq!(plan.cut_after, [false, false, true, true]);
    for group in &plan.groups {
        assert!(group.data.starts_with(JOB_PREFIX));
        assert!(group.data.ends_with(PRINT_END));
        assert_eq!(&group.data[20..24], &[1, 0, 1, 1]);
    }
    options.reverse_order = true;
    assert_eq!(
        encode_pages(&[&a, &b], 24, 2, &options).unwrap().groups[0].page_indices,
        [1, 0, 1]
    );
}

#[test]
fn software_mirror_is_explicit_and_does_not_change_the_canvas_size() {
    let payload = png(2, 240, &[(0, 239, [0, 0, 0, 255])]);
    let normal = encode_pages(&[&payload], 24, 1, &EpsonOptions::default()).unwrap();
    let mirrored = encode_pages(
        &[&payload],
        24,
        1,
        &EpsonOptions {
            mirror: true,
            ..EpsonOptions::default()
        },
    )
    .unwrap();
    let (n, m) = (&normal.groups[0].data, &mirrored.groups[0].data);
    assert_eq!(n.len(), m.len());
    assert_eq!((n[108], n[146]), (0x80, 0));
    assert_eq!((m[108], m[146]), (0, 0x80));
}

#[test]
fn media_prohibitions_are_absolute_recommendations_are_acknowledgeable() {
    let mut payload = status_payload(0, 0);
    payload[22] = 0x20;
    let status = parse_status("LW-Z5000", &payload).unwrap();
    let mut options = EpsonOptions {
        acknowledge_media_recommendations: true,
        ..EpsonOptions::default()
    };
    assert!(status.validate_ready(24).is_err());
    assert!(status.validate_ready_with_options(24, &options).is_err());
    options.cut_mode = CutMode::None;
    status.validate_ready_with_options(24, &options).unwrap();
    payload[22] = 0x10;
    let status = parse_status("LW-Z5000", &payload).unwrap();
    options.cut_mode = CutMode::EachLabel;
    options.half_cut = true;
    assert!(status.validate_ready_with_options(24, &options).is_err());
    payload[22] = 0x04 | 0x08 | 0x02;
    let status = parse_status("LW-Z5000", &payload).unwrap();
    assert!(status.validate_ready(24).is_err());
    let suggested = status.recommended_options().unwrap();
    assert_eq!(suggested.speed, Speed::Low);
    assert_eq!(suggested.density, 3); // No duplicate offset addition.
    assert!(suggested.mirror);
    status.validate_ready_with_options(24, &suggested).unwrap();
    options.half_cut = false;
    status.validate_ready_with_options(24, &options).unwrap(); // Visible override, no cutter prohibition.
    payload[22] = 0;
    payload[8] = 0x80;
    assert!(
        parse_status("LW-Z5000", &payload)
            .unwrap()
            .validate_ready(24)
            .is_err()
    );
    payload[8] = 0;
    payload[20] = 0x20;
    assert!(
        parse_status("LW-Z5000", &payload)
            .unwrap()
            .validate_ready(24)
            .is_err()
    );
}

#[test]
fn ribbon_and_iron_require_verified_width_and_material_rules_not_generic_textile_claims() {
    for material in [146, 150] {
        let mut data = status_payload(0, 0);
        data[4] = material;
        data[3] = 3;
        let status = parse_status("LW-Z5000", &data).unwrap();
        // The legacy default requests a cutter. A permissive SDK cartridge bit cannot
        // override Epson's instruction to use scissors on these supported rolls.
        assert!(status.validate_ready(12).is_err());
        let scissors = status.recommended_options().unwrap();
        assert_eq!(scissors.cut_mode, CutMode::None);
        status.validate_ready_with_options(12, &scissors).unwrap();
        assert!(
            status
                .media_constraints()
                .unwrap()
                .native_material_supported
        );
        let half = EpsonOptions {
            half_cut: true,
            acknowledge_media_recommendations: true,
            ..EpsonOptions::default()
        };
        assert!(status.validate_ready_with_options(12, &half).is_err());
        for mode in [CutMode::EachLabel, CutMode::AfterJob, CutMode::EveryN] {
            let cut = EpsonOptions {
                cut_mode: mode,
                cut_every_n: (mode == CutMode::EveryN).then_some(2),
                acknowledge_media_recommendations: true,
                ..Default::default()
            };
            assert!(status.validate_ready_with_options(12, &cut).is_err());
        }
        // 24 mm is supported on Ribbon/Iron-on with scissors; 36 mm stays rejected.
        data[3] = 5;
        let st24 = parse_status("LW-Z5000", &data).unwrap();
        st24.validate_ready_with_options(24, &scissors).unwrap();
        data[3] = 6;
        let st36 = parse_status("LW-Z5000", &data).unwrap();
        assert!(st36.validate_ready_with_options(36, &scissors).is_err());
        data[3] = 3;
        data[22] = 32;
        let status = parse_status("LW-Z5000", &data).unwrap();
        assert!(status.validate_ready(12).is_err());
        status.validate_ready_with_options(12, &scissors).unwrap();
    }
    // Transfer tape (TR=1): default fails (mirror recommended); recommended_options() passes.
    let mut data = status_payload(0, 0);
    data[4] = 1;
    data[3] = 3;
    let transfer = parse_status("LW-Z5000", &data).unwrap();
    assert!(transfer.validate_ready(12).is_err());
    let rec = transfer.recommended_options().unwrap();
    assert!(rec.mirror);
    transfer.validate_ready_with_options(12, &rec).unwrap();
    // Preprinted artwork is not inferred from TR=Normal or a tape width.
    assert!(
        !parse_status("LW-Z5000", &status_payload(0, 0))
            .unwrap()
            .media_constraints()
            .unwrap()
            .automatic_pattern_identification
    );
}

#[test]
fn unsupported_option_combinations_and_expansion_are_rejected_before_large_allocation() {
    let payload = png(2, 240, &[]);
    for options in [
        EpsonOptions {
            cut_mode: CutMode::None,
            half_cut: true,
            ..EpsonOptions::default()
        },
        EpsonOptions {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(0),
            ..EpsonOptions::default()
        },
        EpsonOptions {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(2),
            half_cut: true,
            ..EpsonOptions::default()
        },
        EpsonOptions {
            half_cut_continuous: true,
            ..EpsonOptions::default()
        },
        EpsonOptions {
            density: 6,
            ..EpsonOptions::default()
        },
    ] {
        assert!(encode_pages(&[&payload], 24, 1, &options).is_err());
    }
    assert!(encode_pages(&[&payload], 24, 100, &EpsonOptions::default()).is_err());
    let too_many = vec![payload.as_slice(); 1001];
    assert!(encode_pages(&too_many, 24, 1, &EpsonOptions::default()).is_err());
    let large = png(MAX_LENGTH_DOTS, 566, &[]);
    let error = encode_pages(&[&large], 50, 99, &EpsonOptions::default()).unwrap_err();
    assert!(error.to_string().contains("64 MB"));
}

#[test]
fn multi_page_completion_requires_the_whole_group_and_rejects_counter_regression() {
    let mut completion = Completion::new(3, 0);
    for (state, pages) in [(0, 0), (2, 0), (2, 1), (0, 1), (2, 2), (0, 2)] {
        assert!(
            !completion
                .observe(&parse_status("LW-Z5000", &status_payload(state, pages)).unwrap())
                .unwrap()
        );
    }
    assert!(
        completion
            .observe(&parse_status("LW-Z5000", &status_payload(0, 3)).unwrap())
            .unwrap()
    );
    assert!(
        completion
            .observe(&parse_status("LW-Z5000", &status_payload(0, 2)).unwrap())
            .is_err()
    );
    assert!(
        Completion::new(3, 0)
            .observe(&parse_status("LW-Z5000", &status_payload(0, 4)).unwrap())
            .is_err()
    );
}

#[tokio::test]
async fn every_n_uses_one_tcp_and_one_reservation_with_per_group_counter_reset() {
    let (listener, udp, target) = bind_tcp_udp_pair().await;
    let payload = png(16, 240, &[]);
    let options = EpsonOptions {
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(2),
        ..EpsonOptions::default()
    };
    let plan = encode_pages(
        &[&payload, &payload, &payload, &payload, &payload],
        24,
        1,
        &options,
    )
    .unwrap();
    let expected: Vec<u8> = plan
        .groups
        .iter()
        .flat_map(|g| g.data.iter().copied())
        .collect();
    let tcp_peer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, expected);
        assert!(
            timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
    });
    let udp_peer = tokio::spawn(async move {
        let mut resets = 0;
        let mut status_reads = 0;
        let mut claims = 0;
        let mut releases = 0;
        let mut checks = 0;
        let mut token = None;
        loop {
            let mut packet = [0; 32];
            let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
            let id = packet[24..].to_vec();
            if let Some(expected) = &token {
                assert_eq!(&id, expected)
            } else {
                token = Some(id)
            }
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let body = match command {
                2 => {
                    claims += 1;
                    vec![3, 0, 0]
                }
                4 => {
                    checks += 1;
                    vec![3, 0, 0]
                }
                3 => {
                    releases += 1;
                    vec![3, 0, 0]
                }
                0x101 => {
                    resets += 1;
                    status_reads = 0;
                    vec![]
                }
                0x100 => vec![0x10],
                1 => {
                    status_reads += 1;
                    if resets == 0 || status_reads == 1 {
                        status_payload(0, 0)
                    } else if status_reads == 2 {
                        status_payload(2, 0)
                    } else {
                        status_payload(0, [2, 2, 1][resets - 1])
                    }
                    .to_vec()
                }
                _ => panic!("Unexpected command"),
            };
            udp.send_to(&reply(&packet, &body), peer).await.unwrap();
            if command == 3 {
                break;
            }
        }
        assert_eq!((claims, checks, resets, releases), (1, 3, 3, 1));
    });
    let session = Session::open(target).await.unwrap();
    session.ownership(2).await.unwrap();
    let media = parse_status("LW-Z5000", &status_payload(0, 0)).unwrap();
    print_owned(&session, &plan, 24, &options, &media)
        .await
        .unwrap();
    session.ownership(3).await.unwrap();
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();
}

#[test]
fn frozen_material_comparison_ignores_transient_state_and_counters() {
    let expected = parse_status("LW-Z5000", &status_payload(0, 1)).unwrap();
    let mut current = status_payload(2, 7);
    current[19] = 9; // Job ID is transient, not a cartridge identity.
    current[25..29].copy_from_slice(&12000_u32.to_be_bytes());
    same_media(&expected, &parse_status("LW-Z5000", &current).unwrap()).unwrap();
}

#[tokio::test]
async fn changed_expected_material_is_rejected_before_reservation_and_tcp_connection() {
    // Every fresh material below remains individually printable with these options.
    // The test therefore proves frozen-identity comparison, not an incidental media rejection.
    for (field, value) in [(4, 146), (17, 1), (22, 4)] {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let mut data = status_payload(0, 0);
        data[3] = 3; // 12 mm Normal in the caller's frozen snapshot.
        let expected = parse_status("LW-Z5000", &data).unwrap();
        data[field] = value;
        let current = parse_status("LW-Z5000", &data).unwrap();
        let options = EpsonOptions {
            speed: Speed::Low,
            cut_mode: CutMode::None,
            ..EpsonOptions::default()
        };
        current.validate_ready_with_options(12, &options).unwrap();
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
                    let mut info = vec![0; 64];
                    let name = b"EPSON LW-Z5000";
                    info[..name.len()].copy_from_slice(name);
                    info
                } else {
                    assert_eq!(command, 1);
                    data.to_vec()
                };
                udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            }
            assert_eq!(commands, [5, 1]);
            let mut extra = [0; 32];
            assert!(
                timeout(Duration::from_millis(100), udp.recv_from(&mut extra))
                    .await
                    .is_err(),
                "must not reserve/reset after a material change"
            );
        });
        let png = png(16, 120, &[]);
        let error = print_pages_at(target, MODEL, &[&png], 12, 1, &options, Some(&expected))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("装载耗材已变化"), "{error}");
        assert!(
            timeout(Duration::from_millis(100), tcp.accept())
                .await
                .is_err(),
            "no print TCP connection may open"
        );
        server.await.unwrap();
    }
}
