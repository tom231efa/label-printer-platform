use super::*;
use crate::models::brother::{P900, PT9800};
use crate::protocol::brother::{self, STATUS_REQUEST, media, status};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn png(width: u32, height: u32, marks: &[(u32, u32)]) -> Vec<u8> {
    let mut image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    for &(x, y) in marks {
        image.put_pixel(x, y, Rgba([0, 0, 0, 255]));
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

fn pt9800_frame(state_type: u8, width: u8, media_type: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x61, 0x30]);
    f[10] = width;
    f[11] = media_type;
    f[18] = state_type;
    // PT-9800PCN fixes byte 6 (battery), byte 24 (tape color), byte 25 (text color) to 0x00.
    f
}

fn pt9800_opts() -> PrintOptions {
    PrintOptions {
        series: &PT9800,
        ..PrintOptions::default()
    }
}

fn unpack_packbits(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let header = src[i] as i8;
        i += 1;
        if header >= 0 {
            let count = (header as usize) + 1;
            out.extend_from_slice(&src[i..i + count]);
            i += count;
        } else if header != -128 {
            let count = (1 - i16::from(header)) as usize;
            out.resize(out.len() + count, src[i]);
            i += 1;
        }
    }
    out
}

fn parse_raster_lines(mut slice: &[u8]) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    while let Some(&tag) = slice.first() {
        match tag {
            0x5a => {
                lines.push(vec![0u8; 48]);
                slice = &slice[1..];
            }
            0x47 => {
                let len = u16::from_le_bytes([slice[1], slice[2]]) as usize;
                let decoded = unpack_packbits(&slice[3..3 + len]);
                assert_eq!(decoded.len(), 48);
                lines.push(decoded);
                slice = &slice[3 + len..];
            }
            0x0c | 0x1a => {
                assert_eq!(slice.len(), 1);
                break;
            }
            other => panic!("unexpected raster tag 0x{other:02x}"),
        }
    }
    lines
}

#[test]
fn pt9800_wire_standard_exact_bytes_and_pin_mapping() {
    let payload = png(57, 320, &[(0, 0), (1, 319)]);
    let opts = pt9800_opts();
    let job = encode_job(&[&payload], 24, &opts).unwrap();
    assert_eq!(job.pages.len(), 1);
    let page = &job.pages[0];
    assert!(page[..200].iter().all(|&b| b == 0));
    assert_eq!(&page[200..206], &[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
    // ESC i c (5B): valid=0x84, media=0x00, width=24, length=0x00, fine=0x00
    assert_eq!(
        &page[206..214],
        &[0x1b, 0x69, 0x63, 0x84, 0x00, 24, 0x00, 0x00]
    );
    // ESC i M (auto_cut=0x40), ESC i A (cut_every=1), ESC i K (!chain=0x08), ESC i d (14), M 02
    assert_eq!(&page[214..218], &[0x1b, 0x69, 0x4d, 0x40]);
    assert_eq!(&page[218..222], &[0x1b, 0x69, 0x41, 0x01]);
    assert_eq!(&page[222..226], &[0x1b, 0x69, 0x4b, 0x08]);
    assert_eq!(&page[226..231], &[0x1b, 0x69, 0x64, 14, 0]);
    assert_eq!(&page[231..233], &[0x4d, 0x02]);
    assert_eq!(page.last(), Some(&0x1a));

    let lines = parse_raster_lines(&page[233..]);
    assert_eq!(lines.len(), 57);
    // 24 mm tape: right_margin = 32 -> pin 32 = byte 4 bit 7 (0x80), pin 351 = byte 43 bit 0 (0x01).
    assert_eq!(lines[0][4], 0x80);
    assert_eq!(lines[0].iter().map(|b| b.count_ones()).sum::<u32>(), 1);
    assert_eq!(lines[1][43], 0x01);
    assert_eq!(lines[1].iter().map(|b| b.count_ones()).sum::<u32>(), 1);
    for blank in &lines[2..] {
        assert!(blank.iter().all(|&b| b == 0));
    }

    // Uncompressed M 00 mode emits raw 48-byte `G 30 00 <48B>` lines.
    let raw = encode_job_with_config(
        &[&payload],
        24,
        &opts,
        WireConfig {
            compression: Compression::None,
        },
    )
    .unwrap();
    assert_eq!(&raw.pages[0][231..233], &[0x4d, 0x00]);
    assert_eq!(&raw.pages[0][233..236], &[0x47, 48, 0]);
    assert_eq!(raw.pages[0].len(), 206 + 28 + 57 * 51);
}

#[test]
fn pt9800_all_seven_tape_widths_and_pin_centers() {
    let widths = [
        (4u8, 48u32, 168u32),
        (6, 64, 160),
        (9, 106, 139),
        (12, 150, 117),
        (18, 234, 75),
        (24, 320, 32),
        (36, 384, 0),
    ];
    let opts = pt9800_opts();
    for (width_mm, pins, right_margin) in widths {
        assert_eq!(pins + 2 * right_margin, 384, "width {width_mm}");
        let payload = png(57, pins, &[(0, 0), (0, pins - 1)]);
        let encoded = encode_job(&[&payload], width_mm, &opts).unwrap();
        let page = &encoded.pages[0];
        assert_eq!(page[211], width_mm, "ESC i c width byte");
        let lines = parse_raster_lines(&page[233..]);
        assert_eq!(lines.len(), 57);
        let first_pin = right_margin;
        let last_pin = right_margin + pins - 1;
        assert_ne!(
            lines[0][(first_pin / 8) as usize] & (0x80 >> (first_pin % 8)),
            0
        );
        assert_ne!(
            lines[0][(last_pin / 8) as usize] & (0x80 >> (last_pin % 8)),
            0
        );
        assert_eq!(lines[0].iter().map(|b| b.count_ones()).sum::<u32>(), 2);
    }
    for unsupported in [5u8, 11, 21, 25, 31] {
        assert!(PT9800.tape(unsupported).is_err(), "width {unsupported}");
    }
}

#[test]
fn pt9800_high_resolution_and_high_speed_wire_bytes_and_hg_gating() {
    let page_hi = png(114, 320, &[(0, 0)]);
    let hi_opts = PrintOptions {
        series: &PT9800,
        resolution: Resolution::HighResolution,
        half_cut: true,
        margin_dots: 28,
        expected_media_type: Some(0x09),
        ..PrintOptions::default()
    };
    let hi = encode_job(&[&page_hi], 24, &hi_opts).unwrap();
    let p = &hi.pages[0];
    // ESC i c: valid=0x86, media=0x09, width=24, length=0x00, fine=0x01 (360×720)
    assert_eq!(
        &p[206..214],
        &[0x1b, 0x69, 0x63, 0x86, 0x09, 24, 0x00, 0x01]
    );
    // ESC i K: 0x40 (720 dpi) | 0x08 (!chain) | 0x04 (half_cut) = 0x4C
    assert_eq!(&p[222..226], &[0x1b, 0x69, 0x4b, 0x4c]);
    assert_eq!(&p[226..231], &[0x1b, 0x69, 0x64, 28, 0]);

    let page_fast = png(29, 320, &[(0, 0)]);
    let fast_opts = PrintOptions {
        series: &PT9800,
        resolution: Resolution::HighSpeed,
        margin_dots: 7,
        expected_media_type: Some(0x09),
        ..PrintOptions::default()
    };
    let fast = encode_job(&[&page_fast], 24, &fast_opts).unwrap();
    let fp = &fast.pages[0];
    // ESC i c: valid=0x86, media=0x09, width=24, length=0x00, fine=0x00 (360×180)
    assert_eq!(
        &fp[206..214],
        &[0x1b, 0x69, 0x63, 0x86, 0x09, 24, 0x00, 0x00]
    );
    // ESC i K: 0x01 (180 dpi) | 0x08 (!chain) = 0x09
    assert_eq!(&fp[222..226], &[0x1b, 0x69, 0x4b, 0x09]);
    assert_eq!(&fp[226..231], &[0x1b, 0x69, 0x64, 7, 0]);

    // HG status (color bytes 0x00, battery 0x00) passes validation for HighResolution & HighSpeed.
    let hg_status = brother::parse_status(&pt9800_frame(0, 24, 0x09)).unwrap();
    hi_opts.validate_for_status(&hg_status, 24).unwrap();
    fast_opts.validate_for_status(&hg_status, 24).unwrap();

    // TZ laminated (0x01) is rejected for HighResolution and HighSpeed even if text_color were 0x08.
    let mut tz_frame = pt9800_frame(0, 24, 0x01);
    tz_frame[24] = 0x01;
    tz_frame[25] = 0x08;
    let tz_status = brother::parse_status(&tz_frame).unwrap();
    let hi_auto = PrintOptions {
        expected_media_type: None,
        ..hi_opts.clone()
    };
    assert!(
        hi_auto
            .validate_for_status(&tz_status, 24)
            .unwrap_err()
            .to_string()
            .contains("HG")
    );
    assert!(
        PrintOptions {
            expected_media_type: Some(0x01),
            ..hi_opts.clone()
        }
        .validate()
        .is_err()
    );

    // HighQuality is unsupported on PT-9800PCN.
    assert!(
        PrintOptions {
            resolution: Resolution::HighQuality,
            ..pt9800_opts()
        }
        .validate()
        .is_err()
    );

    // Half-cut allowed on laminated (0x01) and HG (0x09), rejected on non-laminated (0x03).
    let half_std = PrintOptions {
        half_cut: true,
        ..pt9800_opts()
    };
    half_std.validate_for_status(&tz_status, 24).unwrap();
    half_std.validate_for_status(&hg_status, 24).unwrap();
    let non_lam = brother::parse_status(&pt9800_frame(0, 24, 0x03)).unwrap();
    assert!(half_std.validate_for_status(&non_lam, 24).is_err());

    // Unsupported media types (fabric, SZ RFID 0x10, tubes, FLe, flexible, satin) are rejected.
    for bad_kind in [0x04u8, 0x10, 0x11, 0x13, 0x14, 0x15, 0x17] {
        let opts = PrintOptions {
            expected_media_type: Some(bad_kind),
            ..pt9800_opts()
        };
        assert!(opts.validate().is_err(), "media 0x{bad_kind:02x}");
    }
    // Wrong series rejected by codec guard.
    assert!(
        encode_job(
            &[&page_hi],
            24,
            &PrintOptions {
                series: &P900,
                ..PrintOptions::default()
            }
        )
        .is_err()
    );
}

#[test]
fn pt9800_auto_cut_omits_esc_i_a_when_disabled_and_emits_when_enabled() {
    let payload = png(57, 150, &[(0, 0)]);
    let no_cut = PrintOptions {
        series: &PT9800,
        auto_cut: false,
        cut_every: 0,
        special_tape_no_cut: true,
        ..PrintOptions::default()
    };
    let enc_no_cut = encode_job(&[&payload], 12, &no_cut).unwrap();
    let p = &enc_no_cut.pages[0];
    // ESC i c (206..214), ESC i M (214..218), immediately ESC i K (218..222) — NO ESC i A!
    assert_eq!(&p[214..218], &[0x1b, 0x69, 0x4d, 0x00]);
    assert_eq!(&p[218..222], &[0x1b, 0x69, 0x4b, 0x18]);
    assert!(!p[206..230].windows(3).any(|w| w == [0x1b, 0x69, 0x41]));

    let with_cut = PrintOptions {
        series: &PT9800,
        auto_cut: true,
        cut_every: 3,
        ..PrintOptions::default()
    };
    let enc_cut = encode_job(&[&payload], 12, &with_cut).unwrap();
    assert_eq!(&enc_cut.pages[0][218..222], &[0x1b, 0x69, 0x41, 0x03]);
}

#[test]
fn pt9800_multipage_terminators_cut_first_group_and_template_no_init() {
    let page = png(57, 150, &[(0, 0)]);
    let opts = PrintOptions {
        series: &PT9800,
        auto_cut: true,
        cut_every: 2,
        cut_first_group: Some(1),
        half_cut: true,
        chain: true,
        ..PrintOptions::default()
    };
    let job = encode_job(&[&page, &page, &page], 12, &opts).unwrap();
    assert_eq!(job.pages.len(), 3);
    assert_eq!(job.cut_after, vec![true, false, false]);
    assert_eq!(job.half_cut_after, vec![true, true, false]);
    // Page 0: leading short group (1 page), patched ESC i A 01 & !chain (0x0C), ends with 0x1A.
    assert_eq!(
        &job.pages[0][200..206],
        &[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]
    );
    assert_eq!(&job.pages[0][218..222], &[0x1b, 0x69, 0x41, 0x01]);
    assert_eq!(&job.pages[0][222..226], &[0x1b, 0x69, 0x4b, 0x0c]);
    assert_eq!(job.pages[0].last(), Some(&0x1a));
    // Page 1: new sequence starts with 200B init, ESC i A 02, ends with 0x0C.
    assert_eq!(
        &job.pages[1][200..206],
        &[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]
    );
    assert_eq!(&job.pages[1][218..222], &[0x1b, 0x69, 0x41, 0x02]);
    assert_eq!(&job.pages[1][222..226], &[0x1b, 0x69, 0x4b, 0x04]);
    assert_eq!(job.pages[1].last(), Some(&0x0c));
    // Page 2: continuation page without init, ends with 0x1A.
    assert_eq!(&job.pages[2][..3], &[0x1b, 0x69, 0x63]);
    assert_eq!(&job.pages[2][12..16], &[0x1b, 0x69, 0x41, 0x02]);
    assert_eq!(job.pages[2].last(), Some(&0x1a));

    // Template-switched encoding omits 200B invalidate + ESC @ + ESC i a 01.
    let no_init = encode_job_inner(
        &[&page],
        12,
        &pt9800_opts(),
        false,
        WireConfig::default(),
        false,
    )
    .unwrap();
    assert_eq!(&no_init.pages[0][..3], &[0x1b, 0x69, 0x63]);
}

#[test]
fn pt9800_status_parsing_and_error_mask_including_turned_off_bit() {
    let raw = pt9800_frame(0, 24, 0x09);
    let parsed = brother::parse_status(&raw).unwrap();
    assert_eq!((parsed.series_code, parsed.model_code), (0x30, 0x61));
    assert_eq!(status::evaluate(&parsed).category, "ready");
    let desc = media::describe(&serde_json::to_value(&parsed).unwrap(), Some(24));
    assert_eq!(desc["model_name"], "PT-9800PCN");
    assert_eq!(desc["media_name"], "HG 标签带");
    assert_eq!(desc["width_mm"], 24.0);
    assert!(desc["battery_status"].is_null());
    assert_eq!(desc["native_print_allowed"], true);

    // error_1 bit 5 (0x20): Machine turned off -> known stopped error on PT-9800PCN.
    let mut off = raw;
    off[8] = 0x20;
    let st = status::evaluate(&brother::parse_status(&off).unwrap());
    assert_eq!(
        (st.category.as_str(), st.label.as_str(), st.blocking),
        ("stopped", "设备已关机", true)
    );
    assert_eq!(st.issues[0].label, "设备已关机");

    // AC-only PT-9800PCN does not define error_1 bit 3 (weak batteries) or error_2 bit 6 (black mark).
    let mut unknown_bat = raw;
    unknown_bat[8] = 0x08;
    let st_bat = status::evaluate(&brother::parse_status(&unknown_bat).unwrap());
    assert!(st_bat.label.contains("未知状态"), "{}", st_bat.label);

    let mut unknown_bm = raw;
    unknown_bm[9] = 0x40;
    let st_bm = status::evaluate(&brother::parse_status(&unknown_bm).unwrap());
    assert!(st_bm.label.contains("未知状态"), "{}", st_bm.label);

    // Notifications 0x01..=0x04 are known; manual-cut 0x0B is unknown.
    let mut cooling = raw;
    cooling[18] = 0x05;
    cooling[22] = 0x03;
    let st_cool = status::evaluate(&brother::parse_status(&cooling).unwrap());
    assert_eq!(
        (st_cool.category.as_str(), st_cool.label.as_str()),
        ("busy", "冷却中")
    );

    let mut bad_notif = raw;
    bad_notif[18] = 0x05;
    bad_notif[22] = 0x0b;
    let st_bad = status::evaluate(&brother::parse_status(&bad_notif).unwrap());
    assert!(st_bad.label.contains("未知状态"), "{}", st_bad.label);
}

#[tokio::test]
async fn pt9800_mock_lan_direct_print_template_switch_and_error_e2e() {
    // 1. Direct TCP 9100 HighResolution print on HG tape (0x09).
    let page_hi = png(114, 320, &[(0, 0), (1, 319)]);
    let hi_opts = PrintOptions {
        series: &PT9800,
        resolution: Resolution::HighResolution,
        margin_dots: 28,
        expected_media_type: Some(0x09),
        ..PrintOptions::default()
    };
    let expected_hi = encode_job(&[&page_hi], 24, &hi_opts)
        .unwrap()
        .pages
        .pop()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req = [0u8; 3];
        socket.read_exact(&mut req).await.unwrap();
        assert_eq!(req, STATUS_REQUEST);
        socket.write_all(&pt9800_frame(0, 24, 0x09)).await.unwrap();
        let mut received = vec![0u8; expected_hi.len()];
        socket.read_exact(&mut received).await.unwrap();
        assert_eq!(received, expected_hi);
        socket.write_all(&pt9800_frame(6, 24, 0x09)).await.unwrap();
        socket.write_all(&pt9800_frame(1, 24, 0x09)).await.unwrap();
    });
    brother::print_job(&endpoint, &[&page_hi], 24, &hi_opts)
        .await
        .unwrap();
    server.await.unwrap();

    // 2. Template-mode switch -> pt-G-9800 without initialize -> restore Template mode.
    let page_std = png(57, 320, &[(0, 0)]);
    let std_opts = pt9800_opts();
    let expected_tpl = encode_job_inner(
        &[&page_std],
        24,
        &std_opts,
        false,
        WireConfig::default(),
        false,
    )
    .unwrap()
    .pages
    .pop()
    .unwrap();
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint2 = format!("tcp://{}", listener2.local_addr().unwrap());
    let server2 = tokio::spawn(async move {
        let (mut socket, _) = listener2.accept().await.unwrap();
        let mut head = [0u8; 7];
        socket.read_exact(&mut head).await.unwrap();
        assert_eq!(head, [0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x53]);
        socket.write_all(&pt9800_frame(0, 24, 0x01)).await.unwrap();
        let mut received = vec![0u8; expected_tpl.len()];
        socket.read_exact(&mut received).await.unwrap();
        assert_eq!(received, expected_tpl);
        socket.write_all(&pt9800_frame(1, 24, 0x01)).await.unwrap();
        let mut restore = [0u8; 4];
        socket.read_exact(&mut restore).await.unwrap();
        assert_eq!(restore, [0x1b, 0x69, 0x61, 0x03]);
    });
    brother::print_job_from_template(&endpoint2, &[&page_std], 24, &std_opts)
        .await
        .unwrap();
    server2.await.unwrap();

    // 3. Mid-print error_1 bit 5 (Machine turned off) fails cleanly.
    let expected_std = encode_job(&[&page_std], 24, &std_opts)
        .unwrap()
        .pages
        .pop()
        .unwrap();
    let listener3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint3 = format!("tcp://{}", listener3.local_addr().unwrap());
    let server3 = tokio::spawn(async move {
        let (mut socket, _) = listener3.accept().await.unwrap();
        let mut req = [0u8; 3];
        socket.read_exact(&mut req).await.unwrap();
        socket.write_all(&pt9800_frame(0, 24, 0x01)).await.unwrap();
        let mut received = vec![0u8; expected_std.len()];
        socket.read_exact(&mut received).await.unwrap();
        let mut err = pt9800_frame(2, 24, 0x01);
        err[8] = 0x20;
        socket.write_all(&err).await.unwrap();
    });
    let err = brother::print_job(&endpoint3, &[&page_std], 24, &std_opts)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("设备已关机"), "{err}");
    server3.await.unwrap();
}
