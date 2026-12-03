use super::options::{PrintOptions, Resolution};
use super::*;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use tokio::net::TcpListener;

fn png(width: u32, mark: bool) -> Vec<u8> {
    let mut image = RgbaImage::from_pixel(width, 150, Rgba([255; 4]));
    if mark {
        image.put_pixel(0, 0, Rgba([0, 0, 0, 255]));
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

fn frame(kind: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x70, 0x30]);
    f[6] = 4;
    f[10] = 12;
    f[11] = 1;
    f[18] = kind;
    f[24] = 1;
    f[25] = 8;
    f
}

fn controls(page: &[u8]) -> &[u8] {
    if page.starts_with(&[0; 200]) {
        &page[206..]
    } else {
        page
    }
}

#[test]
fn real_multipage_and_copies_use_one_initialization_and_physical_page_numbers() {
    let a = png(57, true);
    let b = png(63, false);
    let options = PrintOptions {
        copies: 2,
        cut_every: 3,
        ..Default::default()
    };
    let job = encode_job(&[&a, &b], 12, &options).unwrap();
    assert_eq!(job.pages.len(), 4);
    assert_eq!(
        job.encoded_bytes,
        job.pages.iter().map(Vec::len).sum::<usize>()
    );
    for (i, p) in job.pages.iter().enumerate() {
        assert_eq!(p.starts_with(&[0; 200]), i == 0);
        let c = controls(p);
        assert_eq!(c[11], [0, 1, 1, 2][i]);
        assert_eq!(p.last(), Some(if i == 3 { &0x1a } else { &0x0c }));
        assert_eq!(&c[17..21], &[0x1b, 0x69, 0x41, 3]);
        assert_eq!(
            u32::from_le_bytes(c[7..11].try_into().unwrap()),
            [57, 63, 57, 63][i]
        );
    }
    assert_eq!(
        controls(&job.pages[0])[32..105],
        controls(&job.pages[2])[32..105]
    );
}

#[test]
fn every_documented_cut_bit_and_little_endian_margin_are_encoded() {
    let payload = png(57, false);
    let cases = [
        (PrintOptions::default(), 0x40, 0x08, 1),
        (
            PrintOptions {
                auto_cut: false,
                cut_every: 0,
                ..Default::default()
            },
            0,
            0x08,
            0,
        ),
        (
            PrintOptions {
                half_cut: true,
                ..Default::default()
            },
            0x40,
            0x0c,
            1,
        ),
        (
            PrintOptions {
                chain: true,
                ..Default::default()
            },
            0x40,
            0x00,
            1,
        ),
        (
            PrintOptions {
                auto_cut: false,
                cut_every: 0,
                chain: true,
                ..Default::default()
            },
            0,
            0,
            0,
        ),
        (
            PrintOptions {
                special_tape_no_cut: true,
                auto_cut: false,
                cut_every: 0,
                ..Default::default()
            },
            0,
            0x18,
            0,
        ),
        (
            PrintOptions {
                mirror: true,
                cut_every: 99,
                margin_dots: 300,
                ..Default::default()
            },
            0xc0,
            0x08,
            99,
        ),
    ];
    for (o, m, k, n) in cases {
        let job = encode_job(&[&payload], 12, &o).unwrap();
        let p = controls(&job.pages[0]);
        assert_eq!(
            &p[13..25],
            &[
                0x1b, 0x69, 0x4d, m, 0x1b, 0x69, 0x41, n, 0x1b, 0x69, 0x4b, k
            ]
        );
        assert_eq!(&p[28..30], &o.margin_dots.to_le_bytes());
    }
}

#[test]
fn anisotropic_modes_use_real_raster_lengths_and_driver_quality_flag() {
    let cases = [
        (Resolution::Standard, 360, 14, 114, 0x84, 0x00, 0x08),
        (Resolution::HighResolution, 720, 28, 228, 0x86, 0x09, 0x48),
        (Resolution::HighSpeed, 180, 7, 57, 0x86, 0x09, 0x09),
        (Resolution::HighQuality, 360, 14, 114, 0xc4, 0x00, 0x08),
    ];
    for (resolution, dpi, margin, width, valid, media, advanced) in cases {
        let o = PrintOptions {
            resolution,
            margin_dots: margin,
            ..Default::default()
        };
        assert_eq!(o.series.head_dpi, 360);
        assert_eq!(o.feed().unwrap().dpi, dpi);
        let payload = png(width, false);
        let job = encode_job(&[&payload], 12, &o).unwrap();
        let p = controls(&job.pages[0]);
        assert_eq!(&p[3..5], &[valid, media]);
        assert_eq!(u32::from_le_bytes(p[7..11].try_into().unwrap()), width);
        assert_eq!(p[24], advanced);
        assert_eq!(p.len(), 33 + width as usize * 73);
        o.validate_for_status(&parse_status(&frame(0)).unwrap(), 12)
            .unwrap();
    }
}

#[test]
fn dangerous_material_option_mismatches_are_rejected_without_silent_substitution() {
    let mut f = frame(0);
    let half = PrintOptions {
        half_cut: true,
        ..Default::default()
    };
    f[11] = 3;
    assert!(
        half.validate_for_status(&parse_status(&f).unwrap(), 12)
            .is_err()
    );
    for resolution in [
        Resolution::HighResolution,
        Resolution::HighSpeed,
        Resolution::HighQuality,
    ] {
        let o = PrintOptions {
            resolution,
            margin_dots: 28,
            ..Default::default()
        };
        for (offset, value) in [(11, 3), (11, 0x14), (25, 0), (25, 1), (24, 0x90)] {
            let mut wrong = frame(0);
            wrong[offset] = value;
            assert!(
                o.validate_for_status(&parse_status(&wrong).unwrap(), 12)
                    .is_err()
            );
        }
        let mut battery = frame(0);
        battery[6] = 0;
        assert_eq!(
            o.validate_for_status(&parse_status(&battery).unwrap(), 12)
                .is_ok(),
            resolution == Resolution::HighQuality
        );
    }
    for kind in [4, 0x15] {
        let mut ribbon = frame(0);
        ribbon[11] = kind;
        let status = parse_status(&ribbon).unwrap();
        assert!(
            PrintOptions::default()
                .validate_for_status(&status, 12)
                .is_err()
        );
        let mut o = PrintOptions {
            expected_media_type: Some(kind),
            special_tape_no_cut: true,
            auto_cut: false,
            cut_every: 0,
            ..Default::default()
        };
        o.validate_for_status(&status, 12).unwrap();
        o.half_cut = true;
        assert!(o.validate().is_err());
        o.half_cut = false;
        o.resolution = Resolution::HighQuality;
        assert!(o.validate().is_err());
    }
    // PVC (12h) and unknown media stay closed; tubes (11h/17h) and FLe (13h) reject default tape options.
    for kind in [0x11, 0x12, 0x13, 0x17, 0xff, 0x77] {
        assert!(
            PrintOptions {
                expected_media_type: Some(kind),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}

#[test]
fn budgets_and_margin_extremes_are_checked_before_transport() {
    let p = png(57, false);
    assert!(encode_job(&[], 12, &PrintOptions::default()).is_err());
    assert!(
        encode_job(
            &[&p],
            12,
            &PrintOptions {
                copies: 0,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(encode_job(&vec![p.as_slice(); 1001], 12, &PrintOptions::default()).is_err());
    assert!(
        encode_job(
            &[&p],
            12,
            &PrintOptions {
                margin_dots: 13,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        encode_job(
            &[&p],
            12,
            &PrintOptions {
                special_tape_no_cut: true,
                ..Default::default()
            }
        )
        .is_err()
    );
    let long = png(1000, false);
    assert!(
        encode_job(
            &[&long],
            12,
            &PrintOptions {
                copies: 1000,
                ..Default::default()
            }
        )
        .is_err()
    );
    for (resolution, margin, max) in [
        (Resolution::Standard, 1800, 10573),
        (Resolution::HighResolution, 3600, 21146),
        (Resolution::HighSpeed, 900, 5286),
    ] {
        let o = PrintOptions {
            resolution,
            margin_dots: margin,
            ..Default::default()
        };
        assert_eq!(o.raster_limits().unwrap().1, max);
        assert!(encode_job(&[&png(max + 1, false)], 12, &o).is_err());
    }
}

#[tokio::test]
async fn template_multipage_waits_per_page_and_restores_only_after_last_completion() {
    let a = png(57, true);
    let b = png(66, false);
    let options = PrintOptions {
        cut_every: 2,
        ..Default::default()
    };
    let expected = encoding::encode_job_inner(&[&a, &b], 12, &options, false, false).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut start = [0; 7];
        socket.read_exact(&mut start).await.unwrap();
        assert_eq!(start, [0x1b, 0x69, 0x61, 1, 0x1b, 0x69, 0x53]);
        socket.write_all(&frame(0)).await.unwrap();
        for page in expected.pages {
            let mut data = vec![0; page.len()];
            socket.read_exact(&mut data).await.unwrap();
            assert_eq!(data, page);
            assert!(
                timeout(Duration::from_millis(20), socket.read_u8())
                    .await
                    .is_err()
            );
            socket.write_all(&frame(1)).await.unwrap();
        }
        let mut restore = [0; 4];
        socket.read_exact(&mut restore).await.unwrap();
        assert_eq!(restore, [0x1b, 0x69, 0x61, 3]);
    });
    print_job_from_template(&endpoint, &[&a, &b], 12, &options)
        .await
        .unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn middle_page_failure_never_sends_remaining_page_or_restore_or_retry() {
    let payload = png(57, false);
    let options = PrintOptions {
        copies: 3,
        cut_every: 2,
        ..Default::default()
    };
    let expected = encoding::encode_job_inner(&[&payload], 12, &options, false, false).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut start = [0; 7];
        socket.read_exact(&mut start).await.unwrap();
        socket.write_all(&frame(0)).await.unwrap();
        for (i, page) in expected.pages.into_iter().take(2).enumerate() {
            let mut data = vec![0; page.len()];
            socket.read_exact(&mut data).await.unwrap();
            assert_eq!(data, page);
            socket
                .write_all(&frame(if i == 0 { 1 } else { 2 }))
                .await
                .unwrap();
        }
        let mut tail = Vec::new();
        socket.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let e = print_job_from_template(&endpoint, &[&payload], 12, &options)
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("第 2/3 张"));
    server.await.unwrap();
}

#[test]
fn status_roundtrips_for_stored_capability_preflight_and_hs3_uses_documented_codes() {
    let original = parse_status(&frame(0)).unwrap();
    let restored: BrotherStatus =
        serde_json::from_value(serde_json::to_value(original).unwrap()).unwrap();
    PrintOptions::default()
        .validate_for_status(&restored, 12)
        .unwrap();
    for (code, width) in [(5, 5.2), (9, 9.0), (11, 11.2), (21, 21.0), (31, 31.0)] {
        assert_eq!(
            media::physical_size(0x17, code, 0),
            (Some(width), None, Some(true))
        );
    }
    for code in [6, 12, 18, 24, 36] {
        assert_eq!(media::physical_size(0x17, code, 0), (None, None, None));
    }
}

#[test]
fn planned_cut_boundaries_count_physical_pages_and_respect_chain_and_special() {
    let payload = png(57, false);
    for (chain, expected) in [
        (false, vec![false, true, false, true, true]),
        (true, vec![false, true, false, true, false]),
    ] {
        let options = PrintOptions {
            copies: 5,
            cut_every: 2,
            half_cut: true,
            chain,
            ..Default::default()
        };
        let job = encode_job(&[&payload], 12, &options).unwrap();
        assert_eq!(job.cut_after, expected);
        assert_eq!(job.half_cut_after, vec![true, true, true, true, !chain]);
    }
    let options = PrintOptions {
        copies: 3,
        auto_cut: false,
        cut_every: 0,
        special_tape_no_cut: true,
        ..Default::default()
    };
    let job = encode_job(&[&payload], 12, &options).unwrap();
    assert_eq!(job.cut_after, vec![false; 3]);
    assert_eq!(job.half_cut_after, vec![false; 3]);
    let last_only = PrintOptions {
        copies: 3,
        auto_cut: false,
        cut_every: 0,
        ..Default::default()
    };
    assert_eq!(
        encode_job(&[&payload], 12, &last_only).unwrap().cut_after,
        vec![false, false, true]
    );
}

#[test]
fn repeated_source_slices_share_budget_but_all_output_pages_are_charged() {
    let mut image = RgbaImage::new(570, 150);
    let mut state = 0x1234_5678u32;
    for pixel in image.pixels_mut() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let color = state.to_le_bytes();
        *pixel = Rgba([color[0], color[1], color[2], 255]);
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    let source = output.into_inner();
    assert!(source.len() * 100 > encoding::MAX_SOURCE_BYTES);
    let refs = vec![source.as_slice(); 100];
    let job = encode_job(&refs, 12, &PrintOptions::default()).unwrap();
    assert_eq!(job.pages.len(), 100);
    assert_eq!(job.encoded_bytes, 206 + 100 * (33 + 570 * 73));
    assert_eq!(controls(&job.pages[0])[11], 0);
    assert_eq!(controls(&job.pages[98])[11], 1);
    assert_eq!(controls(&job.pages[99])[11], 2);
    assert_eq!(job.pages[98].last(), Some(&0x0c));
    assert_eq!(job.pages[99].last(), Some(&0x1a));
}

#[tokio::test]
async fn frozen_media_is_checked_on_print_socket_before_any_initialization_or_raster() {
    let payload = png(57, false);
    let expected = parse_status(&frame(0)).unwrap();
    for (offset, value) in [(11, 3), (10, 18), (17, 1), (24, 6), (25, 1)] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut query = [0u8; 3];
            socket.read_exact(&mut query).await.unwrap();
            assert_eq!(query, STATUS_REQUEST);
            let mut changed = frame(0);
            changed[offset] = value;
            socket.write_all(&changed).await.unwrap();
            let mut tail = Vec::new();
            socket.read_to_end(&mut tail).await.unwrap();
            assert!(tail.is_empty());
        });
        assert!(
            print_job_with_expected_media(
                &endpoint,
                &[&payload],
                12,
                &PrintOptions::default(),
                &expected
            )
            .await
            .is_err()
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn completed_page_with_changed_color_blocks_remaining_pages_without_extra_queries() {
    let payload = png(57, false);
    let expected = parse_status(&frame(0)).unwrap();
    let options = PrintOptions {
        copies: 2,
        ..Default::default()
    };
    let first = encode_job(&[&payload], 12, &options)
        .unwrap()
        .pages
        .remove(0);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        socket.read_exact(&mut query).await.unwrap();
        assert_eq!(query, STATUS_REQUEST);
        socket.write_all(&frame(0)).await.unwrap();
        let mut page = vec![0u8; first.len()];
        socket.read_exact(&mut page).await.unwrap();
        assert_eq!(page, first);
        let mut changed = frame(1);
        changed[24] = 6;
        socket.write_all(&changed).await.unwrap();
        let mut tail = Vec::new();
        socket.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let e = print_job_with_expected_media(&endpoint, &[&payload], 12, &options, &expected)
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("装载耗材已变化"));
    server.await.unwrap();
}

#[test]
fn media_identity_ignores_dynamic_status_phase_and_power_fields() {
    let expected = parse_status(&frame(0)).unwrap();
    let mut bytes = frame(1);
    bytes[6] = 1;
    bytes[19] = 1;
    bytes[21] = 2;
    bytes[22] = 3;
    let actual = parse_status(&bytes).unwrap();
    same_media(&expected, &actual).unwrap();
}

#[test]
fn every_physical_page_repeats_documented_controls_but_initialization_occurs_once() {
    // Raster 1.02 p5 explicitly requires control codes 4..8 on EACH page.
    // Each physical copy repeats the n9=1 control block.
    let payload = png(57, false);
    let options = PrintOptions {
        copies: 5,
        cut_every: 3,
        ..Default::default()
    };
    let job = encode_job(&[&payload], 12, &options).unwrap();
    let stream = job.pages.concat();
    for command in [
        &[0x1b, 0x69, 0x4d][..],
        &[0x1b, 0x69, 0x41][..],
        &[0x1b, 0x69, 0x4b][..],
        &[0x1b, 0x69, 0x64][..],
        &[0x4d, 0][..],
    ] {
        assert_eq!(
            stream
                .windows(command.len())
                .filter(|w| *w == command)
                .count(),
            5
        );
    }
    assert_eq!(stream.windows(2).filter(|w| *w == [0x1b, 0x40]).count(), 1);
    for (index, page) in job.pages.iter().enumerate() {
        let c = controls(page);
        assert_eq!(c[11], [0, 1, 1, 1, 2][index]);
        assert_eq!(&c[17..21], &[0x1b, 0x69, 0x41, 3]);
        assert_eq!(page.last(), Some(if index == 4 { &0x1a } else { &0x0c }));
    }
}

#[test]
fn no_media_type_zero_reports_missing_tape_instead_of_unsupported_media() {
    let options_with_zero = PrintOptions {
        expected_media_type: Some(0x00),
        ..Default::default()
    };
    let err = options_with_zero.validate().unwrap_err();
    assert!(
        format!("{err:#}").contains("未装标签带"),
        "expected 未装标签带, got {err:#}"
    );

    let mut no_media_bytes = frame(0);
    no_media_bytes[11] = 0x00;
    no_media_bytes[10] = 0;
    let no_media_status = parse_status(&no_media_bytes).unwrap();
    for expected_media_type in [None, Some(0x00), Some(0x01)] {
        let options = PrintOptions {
            expected_media_type,
            ..Default::default()
        };
        let err = options
            .validate_for_status(&no_media_status, 12)
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("未装标签带"),
            "expected 未装标签带 for expected_media_type={expected_media_type:?}, got {err:#}"
        );
    }
}
