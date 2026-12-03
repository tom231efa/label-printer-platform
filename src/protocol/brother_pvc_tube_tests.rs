use super::{encode_job, plan_job};
use crate::{
    models,
    protocol::brother::{
        media,
        options::{Handling, PrintOptions, Resolution, handling},
        parse_status, status,
    },
};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use std::io::Cursor;

fn png(width: u32, height: u32, black_pixels: &[(u32, u32)]) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for &(x, y) in black_pixels {
        img.put_pixel(x, y, Luma([0]));
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn e800_frame(model_code: u8, media_type: u8, width_code: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[..4].copy_from_slice(&[0x80, 0x20, 0x42, 0x30]);
    f[4] = model_code;
    f[5] = 0x30;
    f[6] = 4; // AC adapter
    f[10] = width_code;
    f[11] = media_type;
    f[24] = 0x70; // White tube
    f[25] = 0x08; // Black text
    f[26] = 0x08; // Black tube ribbon ink
    f[27] = 0x01; // Tube inserted
    f[28] = 0x01; // Tube ribbon inserted
    f[29] = 0x00; // Tube ribbon healthy
    f
}

fn pvc_opts(half_cut: bool, margin_dots: u16) -> PrintOptions {
    PrintOptions {
        resolution: Resolution::Standard,
        auto_cut: false,
        half_cut,
        chain: false,
        special_tape_no_cut: false,
        cut_every: 0,
        cut_first_group: None,
        margin_dots,
        mirror: false,
        copies: 1,
        expected_media_type: Some(0x12),
        series: &models::brother::E800T,
    }
}

#[test]
fn pvc_tube_all_seven_sizes_encode_18_byte_wire_frames_and_exact_pin_offsets() {
    let sizes: &[(u8, u32, u32, u8)] = &[
        (25, 30, 87, 6),
        (30, 42, 77, 6),
        (35, 48, 70, 7),
        (40, 56, 61, 8),
        (50, 68, 48, 9),
        (60, 78, 37, 11),
        (65, 86, 29, 12),
    ];

    assert_eq!(
        handling(&models::brother::E800T, 0x12),
        Some(Handling::PvcTube)
    );
    assert_eq!(handling(&models::brother::D800, 0x12), None);
    assert_eq!(handling(&models::brother::P900, 0x12), None);

    for &(width_code, printable, skipped, expected_n3) in sizes {
        let img = png(86, printable, &[(0, 0), (85, printable - 1)]);
        let opts = pvc_opts(false, 28);
        assert_eq!(opts.area(width_code).unwrap(), (printable, skipped));
        assert_eq!(opts.margin_limits().unwrap(), (28, 694));
        assert_eq!(opts.raster_limits().unwrap(), (86, 1361));

        let encoded = encode_job(&[&img], width_code, &opts).unwrap();
        let planned = plan_job(&[(86, printable, img.len())], &[0], width_code, &opts).unwrap();
        assert_eq!(
            planned.encoded_bytes, encoded.encoded_bytes,
            "code={width_code}"
        );
        assert_eq!(encoded.cut_after, vec![false], "code={width_code}");
        assert_eq!(encoded.half_cut_after, vec![false], "code={width_code}");

        let page = &encoded.pages[0];
        let body = &page[206..]; // 200 zero invalidate + ESC @ + ESC i a 01
        // ESC i z: PI_RECOVER|PI_WIDTH|PI_KIND (0x86), media 0x12, rounded flat width n3, length 0,
        // 86 raster lines LE, single-page n9 = 2 (marks_last_page = true), n10 = 0.
        assert_eq!(
            &body[..13],
            &[
                0x1b,
                0x69,
                0x7a,
                0x86,
                0x12,
                expected_n3,
                0x00,
                86,
                0,
                0,
                0,
                2,
                0
            ],
            "ESC i z mismatch for code={width_code}"
        );
        // ESC i M 00, NO ESC i A, ESC i K 08 (no_chain, half_cut=false), ESC i d 28 00, M 00.
        assert_eq!(
            &body[13..28],
            &[
                0x1b, 0x69, 0x4d, 0x00, // ESC i M
                0x1b, 0x69, 0x4b, 0x08, // ESC i K
                0x1b, 0x69, 0x64, 28, 0, // ESC i d
                0x4d, 0x00, // M 00
            ],
            "control block mismatch for code={width_code}"
        );
        // Each of 86 raster lines is 3-byte `G 18 00` + 18 data bytes = 21 bytes.
        let raster = &body[28..body.len() - 1];
        assert_eq!(
            raster.len(),
            86 * 21,
            "raster length mismatch for code={width_code}"
        );
        assert_eq!(*body.last().unwrap(), 0x1a);

        // Line 0: pixel (0, 0) lands at pin `skipped`.
        assert_eq!(&raster[0..3], &[0x47, 18, 0]);
        let mut expected_first = [0u8; 18];
        expected_first[(skipped / 8) as usize] |= 0x80 >> (skipped % 8);
        assert_eq!(
            &raster[3..21],
            &expected_first,
            "first pin for code={width_code}"
        );

        // Line 85: pixel (85, printable - 1) lands at pin `skipped + printable - 1`.
        let last_off = 85 * 21;
        assert_eq!(&raster[last_off..last_off + 3], &[0x47, 18, 0]);
        let last_pin = skipped + printable - 1;
        let mut expected_last = [0u8; 18];
        expected_last[(last_pin / 8) as usize] |= 0x80 >> (last_pin % 8);
        assert_eq!(
            &raster[last_off + 3..last_off + 21],
            &expected_last,
            "last pin for code={width_code}"
        );
    }
}

#[test]
fn pvc_tube_half_cut_multipage_and_length_margin_boundaries() {
    let img = png(86, 48, &[(0, 0)]);
    let opts = PrintOptions {
        copies: 3,
        ..pvc_opts(true, 28)
    };
    let encoded = encode_job(&[&img], 35, &opts).unwrap();
    let planned = plan_job(&[(86, 48, img.len())], &[0], 35, &opts).unwrap();
    assert_eq!(planned.encoded_bytes, encoded.encoded_bytes);
    assert_eq!(encoded.pages.len(), 3);
    assert_eq!(encoded.cut_after, vec![false, false, false]);
    assert_eq!(encoded.half_cut_after, vec![true, true, true]);
    assert_eq!(planned.cut_after, encoded.cut_after);
    assert_eq!(planned.half_cut_after, encoded.half_cut_after);

    // Page 1 has 206-byte init prefix, n9 = 0, ESC i K = 0x0c (half_cut + no_chain), end = 0x0c.
    assert_eq!(encoded.pages[0][206 + 11], 0);
    assert_eq!(
        &encoded.pages[0][206 + 17..206 + 21],
        &[0x1b, 0x69, 0x4b, 0x0c]
    );
    assert_eq!(*encoded.pages[0].last().unwrap(), 0x0c);
    // Page 2 has no init prefix, n9 = 1, end = 0x0c.
    assert_eq!(encoded.pages[1][11], 1);
    assert_eq!(*encoded.pages[1].last().unwrap(), 0x0c);
    // Page 3 has no init prefix, n9 = 2 (last page), end = 0x1a.
    assert_eq!(encoded.pages[2][11], 2);
    assert_eq!(*encoded.pages[2].last().unwrap(), 0x1a);

    // Max margin 694 dots: total length 142..=1417 => printable raster lines 1..=29.
    let max_m = pvc_opts(false, 694);
    assert_eq!(max_m.raster_limits().unwrap(), (1, 29));
    let tiny = png(1, 48, &[(0, 0)]);
    encode_job(&[&tiny], 35, &max_m).unwrap();
    let max_at_694 = png(29, 48, &[(0, 0)]);
    encode_job(&[&max_at_694], 35, &max_m).unwrap();
    let too_long_at_694 = png(30, 48, &[(0, 0)]);
    assert!(encode_job(&[&too_long_at_694], 35, &max_m).is_err());

    // Min margin 28 dots: 85 rejected, 86 accepted, 1361 accepted, 1362 rejected.
    let min_m = pvc_opts(false, 28);
    assert!(encode_job(&[&png(85, 48, &[])], 35, &min_m).is_err());
    assert!(encode_job(&[&png(1361, 48, &[])], 35, &min_m).is_ok());
    assert!(encode_job(&[&png(1362, 48, &[])], 35, &min_m).is_err());
}

#[test]
fn pvc_tube_rejects_unsupported_models_modes_and_cut_combinations() {
    // Supported models only: PT-E800T, PT-E800TK, PT-E850TKW (&E800T).
    for (series, code) in [
        (&models::brother::D800, 0x6eu8),
        (&models::brother::D800, 0x74),
        (&models::brother::P900, 0x70),
        (&models::brother::P910BT, 0x78),
        (&models::brother::E550, 0x66),
    ] {
        let bad = PrintOptions {
            series,
            ..pvc_opts(false, 28)
        };
        assert!(
            bad.validate().is_err(),
            "model code {code:#x} must reject PVC"
        );
    }

    // Rejects non-standard modes, auto_cut, cut_every > 0, chain, special_tape_no_cut, mirror, bad margins.
    for bad in [
        PrintOptions {
            resolution: Resolution::HighResolution,
            ..pvc_opts(false, 28)
        },
        PrintOptions {
            resolution: Resolution::HighSpeed,
            ..pvc_opts(false, 28)
        },
        PrintOptions {
            auto_cut: true,
            cut_every: 1,
            ..pvc_opts(false, 28)
        },
        PrintOptions {
            chain: true,
            ..pvc_opts(false, 28)
        },
        PrintOptions {
            special_tape_no_cut: true,
            ..pvc_opts(false, 28)
        },
        PrintOptions {
            mirror: true,
            ..pvc_opts(false, 28)
        },
        pvc_opts(false, 27),
        pvc_opts(false, 695),
    ] {
        assert!(
            bad.validate().is_err(),
            "invalid PVC option must fail: {bad:?}"
        );
    }
    assert!(pvc_opts(false, 28).area(24).is_err());
    assert!(pvc_opts(false, 28).area(36).is_err());
}

#[test]
fn pvc_dual_bay_status_bytes_26_to_29_and_extended_errors_are_evaluated() {
    // 1. All 3 PVC models recognize extended errors 0x14, 0x20, 0x22.
    for model_code in [0x6bu8, 0x6c, 0x6d] {
        for (ext, expected_label) in [
            (0x14u8, "未装套管碳带"),
            (0x20, "套管未正确装入"),
            (0x22, "套管切刀故障"),
        ] {
            let mut f = e800_frame(model_code, 0x12, 35);
            f[7] = ext;
            let st = parse_status(&f).unwrap();
            let ev = status::evaluate(&st);
            assert_eq!(ev.category, "stopped");
            assert_eq!(
                ev.label, expected_label,
                "model={model_code:#x} ext={ext:#x}"
            );
            let errs = status::describe_errors_json(&serde_json::to_value(&st).unwrap());
            assert_eq!(errs[0]["known"], true);
            assert_eq!(errs[0]["message"], expected_label);
        }
    }

    // Non-PVC models (PT-D800W 0x6E, PT-P950NW 0x70) treat 0x14/0x20/0x22 as unknown.
    for model_code in [0x6eu8, 0x70] {
        for ext in [0x14u8, 0x20, 0x22] {
            let mut f = e800_frame(model_code, 0x01, 24);
            f[7] = ext;
            let st = parse_status(&f).unwrap();
            let errs = status::describe_errors_json(&serde_json::to_value(&st).unwrap());
            assert_eq!(
                errs[0]["known"], false,
                "model={model_code:#x} ext={ext:#x}"
            );
        }
    }

    // 2. Dual-bay readiness on PT-E850TKW (0x6D):
    // Tape slot empty (media_type=0x00), tube bay ready => ready (not blocked by "未装标签带")!
    let dual_ready = parse_status(&e800_frame(0x6d, 0x00, 0)).unwrap();
    let ev = status::evaluate(&dual_ready);
    assert!(!ev.blocking, "dual-bay ready tube should not block: {ev:?}");
    pvc_opts(true, 28)
        .validate_for_status(&dual_ready, 35)
        .unwrap();

    // Tape slot holds TZe (0x01) AND tube bay ready => both TZe and PVC validate cleanly.
    let mut tze_and_tube = e800_frame(0x6d, 0x01, 24);
    tze_and_tube[24] = 1;
    let tze_and_tube_st = parse_status(&tze_and_tube).unwrap();
    assert!(!status::evaluate(&tze_and_tube_st).blocking);
    pvc_opts(false, 28)
        .validate_for_status(&tze_and_tube_st, 50)
        .unwrap();

    // Tape slot holds TZe (0x01) and tube bay empty => TZe ready, PVC rejected with "未装 PVC 套管".
    let mut tze_only = e800_frame(0x6d, 0x01, 24);
    tze_only[24] = 1;
    tze_only[27] = 0;
    tze_only[28] = 0;
    let tze_only_st = parse_status(&tze_only).unwrap();
    assert!(!status::evaluate(&tze_only_st).blocking);
    assert!(
        pvc_opts(false, 28)
            .validate_for_status(&tze_only_st, 35)
            .unwrap_err()
            .to_string()
            .contains("未装 PVC 套管")
    );

    // Tape slot empty (0x00) + tube inserted + ribbon missing => stopped "未装套管碳带".
    let mut no_ribbon = e800_frame(0x6d, 0x00, 0);
    no_ribbon[28] = 0;
    let no_ribbon_st = parse_status(&no_ribbon).unwrap();
    let ev = status::evaluate(&no_ribbon_st);
    assert!(ev.blocking);
    assert_eq!(ev.label, "未装套管碳带");
    assert!(
        pvc_opts(false, 28)
            .validate_for_status(&no_ribbon_st, 35)
            .is_err()
    );

    // Tape slot empty (0x00) + tube inserted + ribbon depleted (level 3 or 4) => stopped "套管碳带已用完".
    for level in [3u8, 4] {
        let mut depleted = e800_frame(0x6d, 0x00, 0);
        depleted[29] = level;
        let depleted_st = parse_status(&depleted).unwrap();
        let ev = status::evaluate(&depleted_st);
        assert!(ev.blocking);
        assert_eq!(ev.label, "套管碳带已用完");
        assert!(
            pvc_opts(false, 28)
                .validate_for_status(&depleted_st, 35)
                .is_err()
        );
    }

    // Both bays empty => stopped "未装标签带".
    let mut both_empty = e800_frame(0x6d, 0x00, 0);
    both_empty[27] = 0;
    both_empty[28] = 0;
    let ev = status::evaluate(&parse_status(&both_empty).unwrap());
    assert!(ev.blocking);
    assert_eq!(ev.label, "未装标签带");

    // Explicit 0x12 status: matching width passes, mismatched width fails, plain default fails.
    let pvc35 = parse_status(&e800_frame(0x6d, 0x12, 35)).unwrap();
    pvc_opts(false, 28).validate_for_status(&pvc35, 35).unwrap();
    assert!(pvc_opts(false, 28).validate_for_status(&pvc35, 50).is_err());
    assert!(
        PrintOptions {
            series: &models::brother::E800T,
            ..Default::default()
        }
        .validate_for_status(&pvc35, 35)
        .is_err()
    );

    // media::describe exposes tube_bay on E800T and compatibility_table includes 0x12 only on E800T.
    let desc = media::describe(&serde_json::to_value(&pvc35).unwrap(), Some(35));
    assert_eq!(desc["tube_bay"]["tube_present"], true);
    assert_eq!(desc["tube_bay"]["ribbon_present"], true);
    assert_eq!(desc["tube_bay"]["ready"], true);
    assert_eq!(desc["tube_bay"]["ink_color_name"], "黑色");

    let e800_compat = media::compatibility_table(&models::brother::E800T);
    assert!(
        e800_compat["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["media_type"] == 0x12 && row["native_options_supported"] == true)
    );
    let d800_compat = media::compatibility_table(&models::brother::D800);
    assert!(
        !d800_compat["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["media_type"] == 0x12)
    );
}

#[test]
fn pvc_tube_is_recognized_and_enforces_e800t_series_and_explicit_options() {
    assert_eq!(media::media_name(0x12), Some("PVC 套管"));
    assert_eq!(media::tape_color_name(0x71), Some("其他（热缩管）"));
    for (code, dia_mm) in [
        (25, 2.5),
        (30, 3.0),
        (35, 3.5),
        (40, 4.0),
        (50, 5.0),
        (60, 6.0),
        (65, 6.5),
    ] {
        assert_eq!(
            media::physical_size(0x12, code, 0),
            (Some(dia_mm), None, Some(true))
        );
    }
    assert_eq!(media::physical_size(0x12, 24, 0), (None, None, None));
    assert_eq!(media::physical_size(0x12, 35, 45), (None, None, None));

    let pvc_status = parse_status(&e800_frame(0x6d, 0x12, 35)).unwrap();
    assert!(!status::evaluate(&pvc_status).blocking);
    let desc = media::describe(&serde_json::to_value(&pvc_status).unwrap(), Some(35));
    assert_eq!(
        (
            desc["recognized"].as_bool(),
            desc["media_name"].as_str(),
            desc["width_mm"].as_f64(),
            desc["continuous"].as_bool(),
            desc["native_encoding_supported"].as_bool(),
            desc["native_print_allowed"].as_bool(),
        ),
        (
            Some(true),
            Some("PVC 套管"),
            Some(3.5),
            Some(true),
            Some(false),
            Some(false)
        )
    );
    assert!(
        desc["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("PVC 套管"))
    );
    for series in [&models::brother::E800T, &models::brother::D800] {
        let err = PrintOptions {
            series,
            expected_media_type: Some(0x12),
            margin_dots: 28,
            ..Default::default()
        }
        .validate()
        .unwrap_err()
        .to_string();
        assert!(err.contains("PVC 套管"), "got: {err}");
    }
    let status_err = PrintOptions {
        series: &models::brother::E800T,
        ..Default::default()
    }
    .validate_for_status(&pvc_status, 24)
    .unwrap_err()
    .to_string();
    assert!(status_err.contains("PVC 套管"), "got: {status_err}");
}

/// A dual-bay printer keeps reporting its tape slot in byte 10 while it prints a tube, so the
/// completion check compares against the status that started the job, not the tube size.
#[tokio::test]
async fn pvc_job_completes_on_a_dual_bay_printer_whose_tape_slot_is_empty() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let img = png(86, 48, &[(0, 0)]);
    let opts = pvc_opts(true, 28);
    let expected = encode_job(&[&img], 35, &opts).unwrap().encoded_bytes;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let printer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0; 3];
        stream.read_exact(&mut request).await.unwrap();
        // Tape slot empty (type 0, width 0), tube bay loaded and ready.
        let idle = e800_frame(0x6d, 0x00, 0);
        stream.write_all(&idle).await.unwrap();
        let mut data = vec![0; expected];
        stream.read_exact(&mut data).await.unwrap();
        let mut done = idle;
        done[18] = 0x01;
        stream.write_all(&done).await.unwrap();
    });
    crate::protocol::brother::print_job(&format!("tcp://{address}"), &[&img], 35, &opts)
        .await
        .unwrap();
    printer.await.unwrap();
}
