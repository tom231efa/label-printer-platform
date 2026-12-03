//! Models built from official references only. The expected bytes follow the LW-Print SDK
//! command tables; none of these Level-3 frames was captured from a device.
use super::options::{CutMode, EpsonOptions, HALF_CUT_36MM_TO_REASON, Speed, UNREADABLE_LIMITS};
use super::tests::{bind_tcp_udp_pair, png, reply, status_payload};
use super::*;
use tokio::io::AsyncReadExt;

const LEVEL_3: [&str; 3] = ["LW-1000P", "OK1000P", "LW-PX800"];

/// A synthesized 20-byte status, the head of the 78-byte layout: idle or `state`, 24 mm Normal.
fn short_status(state: u8, pages: u16) -> [u8; 20] {
    let mut value = [0; 20];
    value[0] = 20;
    value[1] = state;
    value[3] = 5; // SDK TW=5 -> 24 mm.
    value[12..14].copy_from_slice(&pages.to_be_bytes());
    value
}

/// How often a command with this opcode and total length starts in the data.
fn commands(data: &[u8], opcode: u8, length: u8) -> usize {
    data.windows(4)
        .filter(|window| *window == [0x1b, b'{', length, opcode])
        .count()
}

fn refusal(model: &str, page: &[u8], options: &EpsonOptions) -> String {
    encode_pages(model, &[page], 24, 1, options)
        .unwrap_err()
        .to_string()
}

#[test]
fn command_level_3_sends_l_t_h_s_per_page_and_neither_x_o_nor_v() {
    let page = png(3, 288, &[]);
    let options = EpsonOptions {
        speed: Speed::Low,
        ..EpsonOptions::default()
    };
    for model in LEVEL_3 {
        let plan = encode_pages(model, &[&page, &page], 24, 1, &options).unwrap();
        let data = &plan.groups[0].data;
        assert_eq!(&data[..16], JOB_PREFIX);
        assert_eq!(&data[16..26], b"\x1b{\x07C\x01\x01\x01\x01G}");
        assert_eq!(&data[26..33], b"\x1b{\x04D\x05I}");
        assert_eq!(&data[33..39], b"\x1b{\x03GG}");
        assert_eq!(&data[39..49], b"\x1b{\x07L\x03\0\0\0O}");
        assert_eq!(&data[49..57], b"\x1b{\x05T\x03\0W}");
        assert_eq!(&data[57..64], b"\x1b{\x04H\x05M}");
        assert_eq!(&data[64..71], b"\x1b{\x04s\x01t}");
        assert_eq!(&data[71..79], &[0x1b, b'.', 0, 0, 0, 1, 0x20, 0x01]); // 288 dots.
        let page_bytes = 32 + 3 * (8 + 36) + 1;
        assert_eq!(data.len(), 39 + 2 * page_bytes + PRINT_END.len());
        assert_eq!(plan.encoded_bytes, data.len());
        assert_eq!(&data[39 + page_bytes..49 + page_bytes], &data[39..49]);
        for (opcode, length) in [(b'L', 7), (b'T', 5), (b'H', 4), (b's', 4)] {
            assert_eq!(commands(data, opcode, length), 2, "{model} {opcode}");
        }
        for (opcode, length) in [(b'X', 4), (b'o', 5), (b'y', 4), (b'v', 4), (b'Y', 4)] {
            assert_eq!(commands(data, opcode, length), 0, "{model} {opcode}");
        }
    }
}

#[test]
fn command_level_3_has_two_speeds_and_refuses_what_its_command_set_lacks() {
    let page = png(2, 288, &[]);
    for model in LEVEL_3 {
        for speed in [Speed::High, Speed::Low] {
            let options = EpsonOptions {
                speed,
                ..EpsonOptions::default()
            };
            let plan = encode_pages(model, &[&page], 24, 1, &options).unwrap();
            assert_eq!(plan.groups[0].data[68], speed.wire_value());
        }
        let middle = EpsonOptions {
            speed: Speed::Middle,
            ..EpsonOptions::default()
        };
        assert!(refusal(model, &page, &middle).contains("不支持中速"));
        let continuous = EpsonOptions {
            half_cut: true,
            half_cut_continuous: true,
            ..EpsonOptions::default()
        };
        assert!(refusal(model, &page, &continuous).contains("不支持连续半切"));
        let detection = EpsonOptions {
            half_cut_error_detection: true,
            ..EpsonOptions::default()
        };
        assert!(refusal(model, &page, &detection).contains("不支持半切异常检测"));
        let drop_stop = EpsonOptions {
            drop_stop: true,
            ..EpsonOptions::default()
        };
        assert!(refusal(model, &page, &drop_stop).contains("不支持智能感应裁切"));
        // The plain half cut is the job command C, which the SDK sends to every model.
        let half = EpsonOptions {
            half_cut: true,
            ..EpsonOptions::default()
        };
        let plan = encode_pages(model, &[&page], 24, 1, &half).unwrap();
        assert_eq!(&plan.groups[0].data[20..24], &[2, 2, 1, 1]);
    }
}

#[test]
fn geometry_follows_the_360_dpi_table_of_each_model() {
    for model in LEVEL_3 {
        let profile = profile(model).unwrap();
        assert_eq!(max_length_dots(profile), 14_173); // 1000 mm at 360 dpi.
        for (width, dots) in [
            (6, 72),
            (9, 108),
            (12, 144),
            (18, 216),
            (24, 288),
            (36, 384),
        ] {
            assert_eq!(printable_height(profile, width).unwrap(), dots);
            encode_png(model, &png(4, dots, &[]), width).unwrap();
        }
        assert!(printable_height(profile, 50).is_err());
        // The 300 dpi height of the same tape belongs to another model.
        assert!(encode_png(model, &png(4, 240, &[]), 24).is_err());
        encode_png(model, &png(14_173, 72, &[]), 6).unwrap();
        assert!(encode_png(model, &png(14_174, 72, &[]), 6).is_err());
    }
    assert!(encode_png("LW-1000P", &png(4, 44, &[]), 4).is_err());
    for model in ["OK1000P", "LW-PX800"] {
        encode_png(model, &png(4, 44, &[]), 4).unwrap();
    }
    assert!(encode_png("LW-Z9999", &png(4, 240, &[]), 24).is_err());
}

#[test]
fn lw_z5010_is_encoded_exactly_like_lw_z5000() {
    let a = png(5, 240, &[(0, 239, [0, 0, 0, 255]), (4, 0, [0, 0, 0, 255])]);
    let b = png(3, 240, &[]);
    for options in [
        EpsonOptions::default(),
        EpsonOptions {
            speed: Speed::Middle,
            density: 3,
            half_cut: true,
            half_cut_continuous: true,
            mirror: true,
            ..EpsonOptions::default()
        },
        EpsonOptions {
            speed: Speed::Low,
            density: -5,
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(2),
            reverse_order: true,
            ..EpsonOptions::default()
        },
        EpsonOptions {
            cut_mode: CutMode::None,
            ..EpsonOptions::default()
        },
    ] {
        let reference = encode_pages("LW-Z5000", &[&a, &b, &a], 24, 1, &options).unwrap();
        let plan = encode_pages("LW-Z5010", &[&a, &b, &a], 24, 1, &options).unwrap();
        assert_eq!(plan.groups.len(), reference.groups.len());
        for (group, original) in plan.groups.iter().zip(&reference.groups) {
            // The driver the two models share always names drop stop and half-cut error detection.
            assert_eq!(&group.data[26..33], b"\x1b{\x04Y\0Y}");
            assert_eq!(&group.data[33..40], b"\x1b{\x04v\0v}");
            assert_eq!(group.data, original.data);
            assert_eq!(group.expected_pages, original.expected_pages);
            assert_eq!(group.page_indices, original.page_indices);
        }
        assert_eq!(plan.encoded_bytes, reference.encoded_bytes);
        assert_eq!(plan.cut_after, reference.cut_after);
        assert_eq!(plan.half_cut_after, reference.half_cut_after);
    }
    let detection = EpsonOptions {
        half_cut_error_detection: true,
        drop_stop: true,
        ..EpsonOptions::default()
    };
    let plan = encode_pages("LW-Z5010", &[&b], 24, 1, &detection).unwrap();
    assert_eq!(&plan.groups[0].data[26..33], b"\x1b{\x04Y\x01Z}");
    assert_eq!(&plan.groups[0].data[33..40], b"\x1b{\x04v\x01w}");
    // Status layout and media rules are those of the LW-Z5000.
    let mut payload = [0; 78];
    payload[0] = 78;
    payload[3] = 5;
    payload[22] = 0x10; // The cartridge forbids the half cut.
    let status = parse_status("LW-Z5010", &payload).unwrap();
    status.validate_ready(24).unwrap();
    let constraints = status.media_constraints().unwrap();
    assert!(constraints.limits_readable && !constraints.half_cut_allowed);
    assert_eq!(constraints.raw_tape_options, Some(0x10));
    let half_cut = EpsonOptions {
        half_cut: true,
        ..EpsonOptions::default()
    };
    assert!(status.validate_ready_with_options(24, &half_cut).is_err());
}

#[test]
fn a_20_byte_status_is_the_head_of_the_long_layout_without_the_later_fields() {
    let mut bytes = short_status(0, 3);
    bytes[17] = 1;
    bytes[18] = 10;
    bytes[19] = 7;
    let mut long = [0; 78];
    long[0] = 78;
    for model in LEVEL_3 {
        let status = parse_status(model, &bytes).unwrap();
        assert_eq!(status.model, model);
        assert_eq!(status.media_width_mm, Some(24));
        assert_eq!(status.media_type_name, "常规标签带");
        assert_eq!(
            (
                status.completed_pages,
                status.tape_color,
                status.ribbon_color,
                status.job_id
            ),
            (3, 1, 10, 7)
        );
        assert_eq!(status.classification(), "ready");
        assert!(status.warnings.is_empty(), "{:?}", status.warnings);
        let fields: Vec<&str> = status.raw_fields.keys().map(String::as_str).collect();
        assert_eq!(
            fields,
            [
                "EI", "EI2", "EJ", "EJ2", "ER", "ER2", "IR", "JI", "PP", "RC", "RR", "ST", "TC",
                "TO", "TR", "TW"
            ]
        );
        assert_eq!(status.raw_fields["PP"], 3);
        assert!(parse_status(model, &long).is_err());
        assert!(parse_status(model, &bytes[..19]).is_err());
        let mut mislabeled = bytes;
        mislabeled[0] = 78;
        assert!(parse_status(model, &mislabeled).is_err());
    }
    for model in ["LW-Z5000", "LW-Z5010"] {
        assert!(parse_status(model, &bytes).is_err());
    }
    // Unknown states and any error stop the device; nothing is assumed ready.
    for state in [7, 32, 100, 255] {
        let status = parse_status("LW-1000P", &short_status(state, 0)).unwrap();
        assert_eq!(status.classification(), "stopped");
        assert!(status.validate_ready(24).is_err());
    }
    let mut error = short_status(0, 0);
    error[2] = 33;
    assert_eq!(
        parse_status("LW-1000P", &error).unwrap().classification(),
        "stopped"
    );
}

#[test]
fn unreadable_cartridge_limits_are_stated_and_special_tape_stays_closed() {
    let status = parse_status("LW-1000P", &short_status(0, 0)).unwrap();
    let constraints = status.media_constraints().unwrap();
    assert!(!constraints.limits_readable);
    assert_eq!(constraints.raw_tape_options, None);
    assert!(constraints.warnings.iter().any(|w| w == UNREADABLE_LIMITS));
    assert!(constraints.native_material_supported && !constraints.manual_cut_only);
    assert!(constraints.full_cut_allowed && constraints.half_cut_allowed);
    for support in &constraints.material_support {
        let should_open = !matches!(
            support.code,
            64 | 81 | 82 | 84..=88 | 96..=98 | 144 | 151
        );
        assert_eq!(
            support.native_print_enabled, should_open,
            "code {}",
            support.code
        );
        if support.code == 0 {
            assert_eq!(support.native_widths_mm, [6, 9, 12, 18, 24, 36]);
        } else if !should_open {
            assert!(support.native_widths_mm.is_empty());
        }
    }
    assert_eq!(
        status.recommended_options().unwrap(),
        EpsonOptions::default()
    );
    status.validate_ready(24).unwrap();
    let half = EpsonOptions {
        half_cut: true,
        ..EpsonOptions::default()
    };
    status.validate_ready_with_options(24, &half).unwrap();
    assert!(status.validate_ready(12).is_err());
    let middle = EpsonOptions {
        speed: Speed::Middle,
        ..EpsonOptions::default()
    };
    assert!(status.validate_ready_with_options(24, &middle).is_err());
    // Ribbon, iron-on, and magnetic tape require CutMode::None even on 20-byte status models;
    // Transfer tape recommends mirror=true and forbids half-cut; closed codes stay rejected.
    let scissors = EpsonOptions {
        cut_mode: CutMode::None,
        acknowledge_media_recommendations: true,
        ..EpsonOptions::default()
    };
    for material in [146, 150, 147] {
        let mut data = short_status(0, 0);
        data[3] = 3; // 12 mm.
        data[4] = material;
        let status = parse_status("OK1000P", &data).unwrap();
        let constraints = status.media_constraints().unwrap();
        assert!(constraints.native_material_supported, "{material}");
        assert!(!constraints.full_cut_allowed && !constraints.half_cut_allowed);
        assert_eq!(constraints.manual_cut_only, matches!(material, 146 | 150));
        assert!(status.validate_ready(12).is_err(), "{material}");
        status.validate_ready_with_options(12, &scissors).unwrap();
    }
    let mut transfer_data = short_status(0, 0);
    transfer_data[3] = 3;
    transfer_data[4] = 1;
    let transfer = parse_status("OK1000P", &transfer_data).unwrap();
    assert!(transfer.validate_ready(12).is_err());
    let transfer_rec = transfer.recommended_options().unwrap();
    assert!(transfer_rec.mirror);
    transfer
        .validate_ready_with_options(12, &transfer_rec)
        .unwrap();
    for closed in [64, 81, 84, 96, 144, 151] {
        let mut data = short_status(0, 0);
        data[3] = 5;
        data[4] = closed;
        let status = parse_status("OK1000P", &data).unwrap();
        assert!(
            !status
                .media_constraints()
                .unwrap()
                .native_material_supported
        );
        assert!(status.validate_ready_with_options(24, &scissors).is_err());
    }
    // The width confirmation request is part of the short status and still blocks.
    let mut confirm = short_status(0, 0);
    confirm[8] = 0x80;
    assert!(
        parse_status("LW-PX800", &confirm)
            .unwrap()
            .validate_ready(24)
            .is_err()
    );
    // On 36 mm tape, TO bit 0x80 also disables half-cut on the 20-byte status layout.
    confirm[3] = 6;
    let wide = parse_status("LW-1000P", &confirm).unwrap();
    assert!(!wide.media_constraints().unwrap().half_cut_allowed);
    let err = wide.validate_ready_with_options(36, &half).unwrap_err();
    assert_eq!(err.to_string(), HALF_CUT_36MM_TO_REASON);
}

#[test]
fn tape_of_36_mm_and_wider_starts_at_low_speed_without_an_acknowledgement() {
    // The cartridge did not ask for the speed, so another one needs no acknowledgement.
    let fast = EpsonOptions {
        speed: Speed::High,
        ..EpsonOptions::default()
    };
    for (code, width, expected) in [
        (5, 24, Speed::High),
        (6, 36, Speed::Low),
        (7, 50, Speed::Low),
    ] {
        let mut payload = status_payload(0, 0);
        payload[3] = code;
        let status = parse_status("LW-Z5000", &payload).unwrap();
        assert_eq!(status.recommended_options().unwrap().speed, expected);
        status.validate_ready_with_options(width, &fast).unwrap();
    }
    // The same on a model whose status carries no cartridge options.
    let mut short = short_status(0, 0);
    short[3] = 6;
    let status = parse_status("LW-1000P", &short).unwrap();
    assert_eq!(status.recommended_options().unwrap().speed, Speed::Low);
    status.validate_ready_with_options(36, &fast).unwrap();
}

fn identity(name: &[u8]) -> Vec<u8> {
    let mut info = vec![0; 64];
    info[..name.len()].copy_from_slice(name);
    info
}

#[tokio::test]
async fn a_device_reporting_another_model_receives_no_print_data() {
    for (configured, reported, height) in [
        ("LW-Z5010", &b"EPSON LW-Z5000"[..], 240),
        ("LW-Z5000", b"EPSON LW-Z5010", 240),
        ("LW-1000P", b"EPSON LW-Z5000", 288),
        ("LW-Z5000", b"LW-1000P", 240),
        ("OK1000P", b"LW-PX800", 288),
        ("LW-Z5000", b"EPSON LW-Z9999", 240),
    ] {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let server = tokio::spawn(async move {
            let mut packet = [0; 32];
            let (_, peer) = timeout(IO_TIMEOUT, udp.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(packet[16..20], 5_u32.to_be_bytes());
            udp.send_to(&reply(&packet, &identity(reported)), peer)
                .await
                .unwrap();
            assert!(
                timeout(Duration::from_millis(100), udp.recv_from(&mut packet))
                    .await
                    .is_err(),
                "no status query, reservation or reset may follow"
            );
        });
        let page = png(16, height, &[]);
        let error = print_pages_at(
            target,
            configured,
            &[&page],
            24,
            1,
            &EpsonOptions::default(),
            None,
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("不符"), "{error}");
        assert!(
            timeout(Duration::from_millis(100), tcp.accept())
                .await
                .is_err(),
            "no print TCP connection may open"
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn command_level_3_prints_over_loopback_with_20_byte_statuses() {
    let (tcp, udp, target) = bind_tcp_udp_pair().await;
    let page = png(16, 288, &[]);
    let options = EpsonOptions {
        speed: Speed::Low,
        half_cut: true,
        ..EpsonOptions::default()
    };
    let expected = encode_pages("LW-1000P", &[&page], 24, 1, &options)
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
    let udp_peer = tokio::spawn(async move {
        let mut seen = Vec::new();
        let mut statuses = 0;
        loop {
            let mut packet = [0; 32];
            let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            seen.push(command);
            let payload = match command {
                5 => identity(b"LW-1000P"),
                2..=4 => vec![3, 0, 0],
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    statuses += 1;
                    match statuses {
                        // The counter of an earlier job is the baseline, as on the LW-Z5000.
                        1..=3 => short_status(0, 4),
                        4 => short_status(2, 4),
                        _ => short_status(0, 5),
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
    print_pages_at(target, "LW-1000P", &[&page], 24, 1, &options, None)
        .await
        .unwrap();
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();
}
