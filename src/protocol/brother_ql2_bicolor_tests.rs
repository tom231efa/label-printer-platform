//! Unit tests for Brother QL2 (`ql2-bson`) black/red two-color separation parity, 40 MiB
//! payload budget, chip/status roll-color detection, and pre-start network verification.
use super::{
    chip::{Ql2ChipColorStructure, Ql2MediaChipV1, encode_bson_media_chip},
    encoding::{Ql2PrintOptions, encode_job, plan_job},
    encoding_tests::make_rgba_png,
    media::find_media,
    models::{
        BROTHER_SNMP_MEDIA_CHIP_OID, BROTHER_SNMP_STATUS_OID, QL_2150NWB, QL2_SERIES_CODE, Ql2Model,
    },
    net::{
        Ql2LinkTimeouts, Ql2NetTarget, build_snmp_test_reply, encode_oid_arcs_for_test,
        print_job_auto_at, requested_snmp_oid,
    },
    status::{decode_loaded_media_with_chip, is_confirmed_two_color_roll, parse_status},
};
use crate::{imaging::BicolorSeparationMode, protocol::device_state::PrintFailure};
use image::{ImageBuffer, ImageFormat, Rgba, imageops};
use std::{
    io::Cursor,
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

fn ql2_status_frame(model: &Ql2Model, media_type: u8, width: u8, color_code: u8) -> [u8; 32] {
    let mut frame = [0_u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = QL2_SERIES_CODE;
    frame[4] = model.model_code;
    frame[5] = 0x30;
    frame[10] = width;
    frame[11] = media_type;
    frame[15] = 0x01; // Mode 9 advertised
    frame[16] = 0x4B; // 90% remaining
    frame[17] = 0;
    frame[18] = 0x00;
    frame[25] = color_code;
    frame
}

fn sample_chip_62mm(color_type: u8) -> Ql2MediaChipV1 {
    Ql2MediaChipV1 {
        paper_size_id: 259,
        product_name_mm: "62mm".to_owned(),
        product_name_inch: "2.4 in".to_owned(),
        tape_width_cent_inch: 244,
        tape_length_cent_inch: 0,
        media_total_length_mm: 15_240,
        media_constraints: 0,
        media_shape_type: 1,
        effective_print_width_cent_mm: 5_900,
        head_dot_count: 720,
        media_color_type: color_type,
        text_color_1_rgb: [0x00, 0x00, 0x00],
        text_color_2_rgb: if color_type == 1 {
            [0xD6, 0x28, 0x28]
        } else {
            [0x00, 0x00, 0x00]
        },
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

fn decode_packbits_line(packed: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0;
    while i < packed.len() {
        let ctrl = packed[i] as i8;
        i += 1;
        if ctrl >= 0 {
            let count = ctrl as usize + 1;
            out.extend_from_slice(&packed[i..i + count]);
            i += count;
        } else if ctrl != -128 {
            let count = (1 - i32::from(ctrl)) as usize;
            let byte = packed[i];
            i += 1;
            out.resize(out.len() + count, byte);
        }
    }
    assert_eq!(out.len(), expected_len);
    out
}

#[test]
fn confirmed_two_color_roll_combines_chip_and_status_byte_25_safely() {
    let status_with =
        |code: u8| parse_status(&ql2_status_frame(&QL_2150NWB, 0x4A, 62, code)).unwrap();
    let s_bicolor = status_with(0x81);
    let s_mono = status_with(0x01);
    let s_unknown = status_with(0x00);

    // Chip BiColor confirms 0x81 and 0x00, but never overrides explicit monochrome 0x01.
    assert!(is_confirmed_two_color_roll(
        &s_bicolor,
        Some(Ql2ChipColorStructure::BiColor)
    ));
    assert!(is_confirmed_two_color_roll(
        &s_unknown,
        Some(Ql2ChipColorStructure::BiColor)
    ));
    assert!(!is_confirmed_two_color_roll(
        &s_mono,
        Some(Ql2ChipColorStructure::BiColor)
    ));

    // Chip Monochrome overrides even 0x81.
    assert!(!is_confirmed_two_color_roll(
        &s_bicolor,
        Some(Ql2ChipColorStructure::Monochrome)
    ));
    assert!(!is_confirmed_two_color_roll(
        &s_unknown,
        Some(Ql2ChipColorStructure::Monochrome)
    ));
    assert!(!is_confirmed_two_color_roll(
        &s_mono,
        Some(Ql2ChipColorStructure::Monochrome)
    ));

    // Missing or unknown chip falls back to status byte 25 (0x81 only; 0x00 -> mono).
    for chip in [None, Some(Ql2ChipColorStructure::Unknown(9))] {
        assert!(is_confirmed_two_color_roll(&s_bicolor, chip));
        assert!(!is_confirmed_two_color_roll(&s_mono, chip));
        assert!(!is_confirmed_two_color_roll(&s_unknown, chip));
    }

    // decode_loaded_media_with_chip reflects chip-confirmed two-color in display_name.
    let loaded = decode_loaded_media_with_chip(&s_unknown, Some(Ql2ChipColorStructure::BiColor));
    assert!(loaded.two_color_roll);
    assert!(loaded.display_name.contains("（黑红）"));
    let loaded_mono =
        decode_loaded_media_with_chip(&s_bicolor, Some(Ql2ChipColorStructure::Monochrome));
    assert!(!loaded_mono.two_color_roll);
    assert!(!loaded_mono.display_name.contains("（黑红）"));
}

#[test]
fn bicolor_dither_and_mirror_wire_pixels_match_shared_separator_1_to_1() {
    let media = find_media(&QL_2150NWB, "62").unwrap();
    let width = 88_u32;
    let height = media.printable_pins; // 697
    let mut img = ImageBuffer::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    // Paint red gradient, dark charcoal, neutral gray (must stay gray/no red in dither), and orange.
    for y in 0..height {
        for x in 0..width {
            let px = if y < 120 {
                // Reddish gradient
                [220, ((x * 2) % 180) as u8, ((x * 2) % 160) as u8, 255]
            } else if y < 240 {
                // Neutral gray ramp (zero chroma -> no red ink allowed in dither mode)
                let g = (40 + (x * 2) % 180) as u8;
                [g, g, g, 255]
            } else if y < 360 {
                // Asymmetric dark + bright red stripes to exercise mirror order
                if x < 30 {
                    [20, 20, 20, 255]
                } else if x < 55 {
                    [214, 40, 40, 255]
                } else {
                    [255, 255, 255, 255]
                }
            } else {
                [255, 255, 255, 255]
            };
            img.put_pixel(x, y, Rgba(px));
        }
    }
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, ImageFormat::Png).unwrap();
    let png = png.into_inner();

    let color_info: [u8; 16] = [
        0x1B, 0x69, 0x4C, 0x01, 0x02, 0x01, 0x1B, 0x69, 0x43, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        0x00,
    ];
    for mode in [
        BicolorSeparationMode::Threshold,
        BicolorSeparationMode::Dither,
    ] {
        for mirror in [false, true] {
            let opts = Ql2PrintOptions {
                two_color: true,
                bicolor_mode: mode,
                mirror,
                ..Ql2PrintOptions::default_for(&QL_2150NWB)
            };
            let job = encode_job(&QL_2150NWB, &[&png], media, &opts).unwrap();
            let page = &job.pages[0];
            assert!(page.windows(2).any(|w| w == [0x4D, 0x02]));
            assert!(!page.windows(2).any(|w| w == [0x4D, 0x06]));
            let start = page
                .windows(color_info.len())
                .position(|w| w == color_info)
                .expect("bicolor color info present")
                + color_info.len();
            let raster = &page[start..page.len() - 1];

            // Compute expected separation matching preview pipeline (flip BEFORE separate).
            let expected_img = if mirror {
                imageops::flip_horizontal(&img)
            } else {
                img.clone()
            };
            let sep =
                crate::imaging::separate_bicolor_rgba(expected_img.as_raw(), width, height, mode)
                    .unwrap();

            let mut pos = 0;
            for x in 0..width {
                assert_eq!(raster[pos], 0x67, "black frame must use 'g' (no Z/w)");
                let blen = u16::from_be_bytes([raster[pos + 1], raster[pos + 2]]) as usize;
                let black_line = decode_packbits_line(&raster[pos + 3..pos + 3 + blen], 90);
                pos += 3 + blen;

                assert_eq!(raster[pos], 0x67, "red frame must use 'g' (no Z/w)");
                let rlen = u16::from_be_bytes([raster[pos + 1], raster[pos + 2]]) as usize;
                let red_line = decode_packbits_line(&raster[pos + 3..pos + 3 + rlen], 90);
                pos += 3 + rlen;

                for y in 0..height {
                    let pin = media.right_margin_pins + y;
                    let bit = 0x80 >> (pin % 8);
                    let idx = (pin / 8) as usize;
                    let wire_black = (black_line[idx] & bit) != 0;
                    let wire_red = (red_line[idx] & bit) != 0;
                    assert!(!(wire_black && wire_red), "mutual exclusion violated");
                    let px_idx = y as usize * width as usize + x as usize;
                    assert_eq!(wire_black, sep.black_plane[px_idx] != 0);
                    assert_eq!(wire_red, sep.red_plane[px_idx] != 0);
                    if (120..240).contains(&y) {
                        assert!(!wire_red, "neutral gray must never fire red ink");
                    }
                }
            }
            assert_eq!(pos, raster.len());
        }
    }
}

#[test]
fn plan_job_allows_40_mib_for_two_color_and_keeps_20_mib_for_monochrome() {
    let media = find_media(&QL_2150NWB, "62").unwrap();
    let mono_opts = Ql2PrintOptions::default_for(&QL_2150NWB);
    let bicolor_opts = Ql2PrintOptions {
        two_color: true,
        ..Ql2PrintOptions::default_for(&QL_2150NWB)
    };
    let size_25_mib = 25 * 1024 * 1024;
    let size_41_mib = 41 * 1024 * 1024;

    assert!(
        plan_job(
            &QL_2150NWB,
            &[(100, 697, size_25_mib)],
            &[0],
            media,
            &mono_opts
        )
        .is_err()
    );
    assert!(
        plan_job(
            &QL_2150NWB,
            &[(100, 697, size_25_mib)],
            &[0],
            media,
            &bicolor_opts
        )
        .is_ok()
    );
    assert!(
        plan_job(
            &QL_2150NWB,
            &[(100, 697, size_41_mib)],
            &[0],
            media,
            &bicolor_opts
        )
        .is_err()
    );
}

#[tokio::test]
async fn net_bicolor_verification_uses_chip_fallback_and_rejects_unconfirmed_or_swapped_rolls() {
    let media_62 = find_media(&QL_2150NWB, "62").unwrap();
    let png = make_rgba_png(120, 697, &[(4, 4, [214, 40, 40, 255])]);
    let opts_bicolor = Ql2PrintOptions {
        two_color: true,
        ..Ql2PrintOptions::default_for(&QL_2150NWB)
    };

    // 1. Status byte 25 == 0x00 + SNMP chip BiColor -> confirmed via chip, forces M 02 TIFF (no Mode 9).
    let status_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_STATUS_OID);
    let chip_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_MEDIA_CHIP_OID);
    let chip_bicolor = encode_bson_media_chip(&sample_chip_62mm(1))
        .unwrap()
        .to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = listener.local_addr().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let received = Arc::new(AtomicUsize::new(0));
    let recv_sink = received.clone();
    let sink = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        let mut buf = [0_u8; 4096];
        loop {
            let n = sock.read(&mut buf).await.unwrap();
            if n == 0 {
                return data;
            }
            data.extend_from_slice(&buf[..n]);
            recv_sink.store(data.len(), Ordering::SeqCst);
        }
    });
    let mut polls = 0_usize;
    let snmp_task = tokio::spawn(async move {
        let mut pkt = [0_u8; 1024];
        loop {
            let (sz, from) = udp.recv_from(&mut pkt).await.unwrap();
            let req = &pkt[..sz];
            let oid = requested_snmp_oid(req);
            let payload = if oid == chip_oid {
                chip_bicolor.clone()
            } else if oid == status_oid {
                let mut f = ql2_status_frame(&QL_2150NWB, 0x4A, 62, 0x00);
                if received.load(Ordering::SeqCst) > 0 {
                    polls += 1;
                    if polls == 1 {
                        f[19] = 0x01; // Printing
                    }
                }
                f.to_vec()
            } else {
                continue;
            };
            let reply = build_snmp_test_reply(req, None, &payload);
            udp.send_to(&reply, from).await.unwrap();
        }
    });
    let outcome = print_job_auto_at(
        Ql2NetTarget {
            address: tcp_addr,
            agent: Some(agent_addr),
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png],
        media_62,
        &opts_bicolor,
        None,
    )
    .await
    .unwrap();
    let wire = sink.await.unwrap();
    snmp_task.abort();
    assert_eq!(outcome.completed_pages, 1);
    assert!(wire.windows(2).any(|w| w == [0x4D, 0x02]));
    assert!(!wire.windows(2).any(|w| w == [0x4D, 0x06]));

    // 2. Status byte 25 == 0x00 + TCP-only (no SNMP chip) -> PreStart rejected, 0 bytes written.
    let tcp_only = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_only_addr = tcp_only.local_addr().unwrap();
    let peer = tokio::spawn(async move {
        let (mut sock, _) = tcp_only.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql2_status_frame(&QL_2150NWB, 0x4A, 62, 0x00))
            .await
            .unwrap();
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let err = print_job_auto_at(
        Ql2NetTarget {
            address: tcp_only_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png],
        media_62,
        &opts_bicolor,
        None,
    )
    .await
    .unwrap_err();
    peer.await.unwrap();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));

    // 3. Status byte 25 == 0x81 contradicted by SNMP chip Monochrome -> PreStart rejected.
    let status_oid2 = encode_oid_arcs_for_test(&BROTHER_SNMP_STATUS_OID);
    let chip_oid2 = encode_oid_arcs_for_test(&BROTHER_SNMP_MEDIA_CHIP_OID);
    let chip_mono = encode_bson_media_chip(&sample_chip_62mm(0))
        .unwrap()
        .to_vec();
    let contra_tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let contra_addr = contra_tcp.local_addr().unwrap();
    let contra_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let contra_agent = contra_udp.local_addr().unwrap();
    let contra_sink = tokio::spawn(async move {
        let (mut sock, _) = contra_tcp.accept().await.unwrap();
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let contra_snmp = tokio::spawn(async move {
        let mut pkt = [0_u8; 1024];
        loop {
            let (sz, from) = contra_udp.recv_from(&mut pkt).await.unwrap();
            let req = &pkt[..sz];
            let oid = requested_snmp_oid(req);
            let payload = if oid == chip_oid2 {
                chip_mono.clone()
            } else if oid == status_oid2 {
                ql2_status_frame(&QL_2150NWB, 0x4A, 62, 0x81).to_vec()
            } else {
                continue;
            };
            let reply = build_snmp_test_reply(req, None, &payload);
            contra_udp.send_to(&reply, from).await.unwrap();
        }
    });
    let err = print_job_auto_at(
        Ql2NetTarget {
            address: contra_addr,
            agent: Some(contra_agent),
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png],
        media_62,
        &opts_bicolor,
        None,
    )
    .await
    .unwrap_err();
    contra_sink.await.unwrap();
    contra_snmp.abort();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));

    // 4. same_media catches swapping 62 mm bicolor (0x81) to 62 mm monochrome (0x01) before print.
    let expected_bicolor = parse_status(&ql2_status_frame(&QL_2150NWB, 0x4A, 62, 0x81)).unwrap();
    let swap_tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let swap_addr = swap_tcp.local_addr().unwrap();
    let swap_peer = tokio::spawn(async move {
        let (mut sock, _) = swap_tcp.accept().await.unwrap();
        let mut req = [0_u8; 3];
        sock.read_exact(&mut req).await.unwrap();
        sock.write_all(&ql2_status_frame(&QL_2150NWB, 0x4A, 62, 0x01))
            .await
            .unwrap();
        let mut tail = Vec::new();
        sock.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let err = print_job_auto_at(
        Ql2NetTarget {
            address: swap_addr,
            agent: None,
            timeouts: FAST_TIMEOUTS,
        },
        &QL_2150NWB,
        &[&png],
        media_62,
        &Ql2PrintOptions::default_for(&QL_2150NWB),
        Some(&expected_bicolor),
    )
    .await
    .unwrap_err();
    swap_peer.await.unwrap();
    assert!(matches!(
        PrintFailure::find(&err),
        Some(PrintFailure::PreStart { .. })
    ));
}
