//! Byte-level unit tests for Brother QL (`ql-g`) model catalog, DK media tables, PackBits, and
//! raster job planning/encoding.
use super::*;
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgba, RgbaImage};
use std::collections::HashSet;
use std::io::Cursor;

pub(super) fn make_rgba_png(width: u32, height: u32, marks: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for &(x, y, px) in marks {
        img.put_pixel(x, y, Rgba(px));
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn make_gray_png(width: u32, height: u32, marks: &[(u32, u32, u8)]) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for &(x, y, luma) in marks {
        img.put_pixel(x, y, Luma([luma]));
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// Reference PackBits decoder for round-trip verification of compressed raster lines.
fn packbits_decode(encoded: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < encoded.len() {
        let ctrl = encoded[i] as i8;
        i += 1;
        if ctrl >= 0 {
            let count = usize::from(ctrl as u8) + 1;
            out.extend_from_slice(&encoded[i..i + count]);
            i += count;
        } else if ctrl != -128 {
            let count = usize::from((-ctrl) as u8) + 1;
            let val = encoded[i];
            i += 1;
            out.resize(out.len() + count, val);
        }
    }
    out
}

#[test]
fn model_catalog_and_aliases_match_official_specifications() {
    assert_eq!(MODELS.len(), 12);
    assert_eq!(ALIASES.len(), 4);
    assert_eq!(QL_SERIES_CODE, 0x34);
    assert_eq!(BROTHER_USB_VID, 0x04F9);
    assert_eq!(QL_TCP_PORT, 9100);
    assert_eq!(BROTHER_BT_SPP_UUID, "00001101-0000-1000-8000-00805F9B34FB");
    assert_eq!(
        BROTHER_SNMP_STATUS_OID,
        [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 6, 1, 0]
    );

    let expected = [
        (
            "QL-580N", 0x33_u8, 720_u32, 90_usize, 200_usize, 0x2029_u16, true, false, true, false,
        ),
        (
            "QL-600", 0x47, 720, 90, 200, 0x20C0, false, false, false, false,
        ),
        (
            "QL-700", 0x35, 720, 90, 200, 0x2042, false, false, false, false,
        ),
        (
            "QL-710W", 0x36, 720, 90, 200, 0x2043, true, false, true, false,
        ),
        (
            "QL-720NW", 0x37, 720, 90, 200, 0x2044, true, false, true, false,
        ),
        (
            "QL-800", 0x38, 720, 90, 400, 0x209B, false, true, false, true,
        ),
        (
            "QL-810W", 0x39, 720, 90, 400, 0x209C, true, true, true, true,
        ),
        (
            "QL-820NWB",
            0x41,
            720,
            90,
            400,
            0x209D,
            true,
            true,
            true,
            true,
        ),
        (
            "QL-1060N", 0x34, 1296, 162, 350, 0x202A, true, false, true, false,
        ),
        (
            "QL-1100", 0x43, 1296, 162, 350, 0x20A7, false, false, true, true,
        ),
        (
            "QL-1110NWB",
            0x44,
            1296,
            162,
            350,
            0x20A8,
            true,
            false,
            true,
            true,
        ),
        (
            "QL-1115NWB",
            0x45,
            1296,
            162,
            350,
            0x20AB,
            true,
            false,
            true,
            true,
        ),
    ];
    for (name, code, pins, line_bytes, inv, pid, net, two_color, comp, auto_notify) in expected {
        let m = find_by_name(name).unwrap();
        assert_eq!(find_by_name(&format!("Brother {name}")), Some(m));
        assert_eq!(find_by_code(0x34, code), Some(m));
        assert_eq!(find_by_usb_pid(0x04F9, pid), Some(m));
        assert_eq!(
            (m.head_pins, m.line_bytes, m.head_dpi),
            (pins, line_bytes, 300)
        );
        assert_eq!(m.protocol.invalidate_bytes, inv);
        assert_eq!(m.is_networked(), net);
        assert_eq!(m.options.two_color_black_red, two_color);
        assert_eq!(m.protocol.supports_compression, comp);
        assert_eq!(m.protocol.supports_zero_raster, comp);
        assert_eq!(m.protocol.supports_auto_status_notify_cmd, auto_notify);
        assert!(!m.connections.ble, "{name} has no BLE");
        assert!(!m.options.half_cut && !m.options.chain_print && !m.options.special_tape_no_cut);
        assert!(m.agent_identifiers.usb.unwrap().device_id_model.is_empty());
        assert!(m.agent_identifiers.mdns_service.is_none());
    }

    // Confirmed regional `c` aliases map to their base models.
    assert_eq!(find_by_name("QL-810Wc"), Some(&QL_810W));
    assert_eq!(find_by_name("Brother QL-820NWBc"), Some(&QL_820NWB));
    assert_eq!(find_by_name("QL-1100c"), Some(&QL_1100));
    assert_eq!(find_by_name("ql-1110nwbc"), Some(&QL_1110NWB));

    // Next-generation QL (`ql2-bson`) and wrong series codes are excluded.
    for excluded in [
        "QL-2010",
        "QL-2110",
        "QL-2140NW",
        "QL-2150NWB",
        "QL-4110",
        "QL-4150NWB",
        "PT-P950NW",
    ] {
        assert!(find_by_name(excluded).is_none(), "{excluded}");
    }
    assert!(find_by_code(0x30, 0x47).is_none());
    assert!(find_by_code(0x44, 0x32).is_none());

    // QL-11xx high-resolution 300x600 is conservatively closed; QL-600/8xx open.
    for m in [&QL_600, &QL_800, &QL_810W, &QL_820NWB] {
        assert!(m.options.high_resolution_600 && m.high_res_feed.is_some());
    }
    for m in [&QL_1100, &QL_1110NWB, &QL_1115NWB] {
        assert!(!m.options.high_resolution_600 && m.high_res_feed.is_none());
    }
    assert!(QL_600.protocol.reset_mode_at_job_end);
    assert!(!QL_800.protocol.reset_mode_at_job_end);
    assert!(QL_800.transport.usb_mass_storage_editor_lite);
    assert_eq!(QL_800.transport.editor_lite_pids, &[0x209E]);
    assert_eq!(QL_810W.transport.editor_lite_pids, &[0x209F]);
    assert_eq!(QL_700.transport.editor_lite_pids, &[0x2049]);
    assert!(!QL_600.transport.usb_mass_storage_editor_lite);
    assert!(QL_1100.transport.usb_mass_storage_editor_lite);
    assert_eq!(QL_1100.transport.editor_lite_pids, &[0x20A9]);
    assert_eq!(QL_1115NWB.transport.wireless_direct, Some(true));
}

#[test]
fn dk_media_tables_sum_to_head_pins_and_enforce_model_boundaries() {
    for item in MEDIA_720 {
        assert_eq!(
            item.left_margin_pins + item.printable_pins + item.right_margin_pins,
            720,
            "720-pin sum mismatch for {}",
            item.code
        );
    }
    for item in MEDIA_1296 {
        assert_eq!(
            item.left_margin_pins + item.printable_pins + item.right_margin_pins,
            1_296,
            "1296-pin sum mismatch for {}",
            item.code
        );
    }
    // Confirmed QL-1100 62 mm errata correction: left=544, print=696, right=56.
    for code in ["62", "62x29", "62x100"] {
        let m = find_media(&QL_1100, code).unwrap();
        assert_eq!(
            (m.left_margin_pins, m.printable_pins, m.right_margin_pins),
            (544, 696, 56),
            "{code}"
        );
    }
    // QL-1115NWB rejects 103 mm continuous and 103x164 mm die-cut; QL-1100/1110NWB allow them.
    assert!(find_media(&QL_1100, "103").is_ok());
    assert!(find_media(&QL_1110NWB, "103x164").is_ok());
    assert_eq!(find_continuous(&QL_1100, 103).unwrap().wire_width_mm, 104);
    assert_eq!(find_continuous(&QL_1100, 104).unwrap().code, "103");
    assert!(find_media(&QL_1115NWB, "103").is_err());
    assert!(find_media(&QL_1115NWB, "103x164").is_err());
    assert!(find_continuous(&QL_1115NWB, 103).is_err());
    assert!(find_media(&QL_1115NWB, "102").is_ok());
    // 54x29 mm die-cut is confirmed on QL-8xx, absent on QL-600/11xx.
    assert!(find_media(&QL_800, "54x29").is_ok());
    assert!(find_media(&QL_820NWB, "54x29").is_ok());
    assert!(find_media(&QL_600, "54x29").is_err());
    assert!(find_media(&QL_1100, "54x29").is_err());
    // 60x86 mm wire length differs: 86 on QL-8xx, 87 on QL-600 and QL-11xx.
    assert_eq!(
        find_media(&QL_600, "60x86")
            .unwrap()
            .wire_length_for(&QL_600),
        87
    );
    assert_eq!(
        find_media(&QL_800, "60x86")
            .unwrap()
            .wire_length_for(&QL_800),
        86
    );
    assert_eq!(
        find_media(&QL_1100, "60x86")
            .unwrap()
            .wire_length_for(&QL_1100),
        87
    );
    // Every supported medium on each model has a unique (wire_media_type, wire_width, wire_length) key.
    for model in MODELS {
        let list = supported_media(model);
        let mut keys = HashSet::new();
        for item in list {
            let key = (
                item.wire_media_type(),
                item.wire_width_mm,
                item.wire_length_for(model),
            );
            assert!(
                keys.insert(key),
                "duplicate media key {:?} on {}",
                key,
                model.name
            );
            assert_eq!(
                find_by_status(model, key.0, key.1, key.2).map(|m| m.code),
                Some(item.code)
            );
        }
    }
    assert_eq!(media_kind_name(0x00), Some("未装标签卷"));
    assert_eq!(media_kind_name(0x0A), Some("连续卷"));
    assert_eq!(media_kind_name(0x4A), Some("连续卷"));
    assert_eq!(media_kind_name(0x0B), Some("模切标签"));
    assert_eq!(media_kind_name(0x4B), Some("模切标签"));
    assert_eq!(media_kind_name(0x01), None);
}

#[test]
fn official_manual_sample_bytes_match_verbatim() {
    // 1. QL-1100 / QL-1110NWB / QL-1115NWB v1.00 p.5:
    //    103 mm x 164 mm die-cut labels (1822 = 0x071E raster lines):
    //    1B 69 7A 8E 0B 68 A4 1E 07 00 00 00 00
    let die_103 = find_media(&QL_1100, "103x164").unwrap();
    let esc_i_z_die = build_print_info(&QL_1100, die_103, 1822, true, false);
    assert_eq!(
        esc_i_z_die,
        [
            0x1B, 0x69, 0x7A, 0x8E, 0x0B, 0x68, 0xA4, 0x1E, 0x07, 0x00, 0x00, 0x00, 0x00
        ]
    );
    // Verify full encoded job for QL-1100 103x164 mm starts with the exact official sample command.
    let png = make_gray_png(1822, 1200, &[(0, 0, 0)]);
    let job = encode_job(&QL_1100, &[&png], die_103, &QlPrintOptions::default()).unwrap();
    let page = &job.pages[0];
    // 350B invalidate + 2B ESC @ + 4B ESC i a 01 + 4B ESC i ! 00 = offset 360.
    assert!(page[..350].iter().all(|&b| b == 0x00));
    assert_eq!(&page[350..352], &[0x1B, 0x40]);
    assert_eq!(&page[352..356], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(&page[356..360], &[0x1B, 0x69, 0x21, 0x00]);
    assert_eq!(
        &page[360..373],
        &[
            0x1B, 0x69, 0x7A, 0x8E, 0x0B, 0x68, 0xA4, 0x1E, 0x07, 0x00, 0x00, 0x00, 0x00
        ]
    );
    assert_eq!(&page[373..377], &[0x1B, 0x69, 0x4D, 0x40]); // Auto cut
    assert_eq!(&page[377..381], &[0x1B, 0x69, 0x41, 0x01]); // Cut each 1
    assert_eq!(&page[381..385], &[0x1B, 0x69, 0x4B, 0x08]); // Cut at end
    assert_eq!(&page[385..390], &[0x1B, 0x69, 0x64, 0x00, 0x00]); // Die-cut margin = 0
    assert_eq!(&page[390..392], &[0x4D, 0x00]); // Uncompressed
    assert_eq!(&page[392..395], &[0x67, 0x00, 0xA2]); // 162-byte raster line

    // 2. QL-600 v1.02 p.5 & QL-800 v1.01 p.5:
    //    102 mm continuous length tape (1801 = 0x0709 raster lines):
    //    1B 69 7A 86 0A 66 00 09 07 00 00 00 00
    let cont_102 = find_media(&QL_1100, "102").unwrap();
    let esc_i_z_cont = build_print_info(&QL_1100, cont_102, 1801, true, false);
    assert_eq!(
        esc_i_z_cont,
        [
            0x1B, 0x69, 0x7A, 0x86, 0x0A, 0x66, 0x00, 0x09, 0x07, 0x00, 0x00, 0x00, 0x00
        ]
    );

    // 3. Official PackBits example (QL-600 p.31, QL-800 p.33, QL-1100 p.34):
    //    20 x 00h, 22 22, 23 BA BF A2 22 2B -> ED 00 FF 22 05 23 BA BF A2 22 2B
    let mut sample = vec![0x00_u8; 20];
    sample.extend_from_slice(&[0x22, 0x22, 0x23, 0xBA, 0xBF, 0xA2, 0x22, 0x2B]);
    let packed = packbits_encode(&sample);
    assert_eq!(
        packed,
        vec![
            0xED, 0x00, 0xFF, 0x22, 0x05, 0x23, 0xBA, 0xBF, 0xA2, 0x22, 0x2B
        ]
    );
    assert_eq!(packbits_decode(&packed), sample);
}

#[test]
fn packbits_handles_90b_162b_long_runs_and_incompressible_fallback() {
    // 90 bytes all-different -> fallback to 1 literal chunk of 91 bytes (0x59 + 90 bytes).
    let raw90: Vec<u8> = (0..90_u8).collect();
    let enc90 = packbits_encode(&raw90);
    assert_eq!(enc90.len(), 91);
    assert_eq!(enc90[0], 89);
    assert_eq!(packbits_decode(&enc90), raw90);

    // 162 bytes all-different -> fallback splits into 128 + 34 literal chunks (164 bytes total),
    // never emitting a single control byte > 0x7F.
    let raw162: Vec<u8> = (0..162_u8).collect();
    let enc162 = packbits_encode(&raw162);
    assert_eq!(enc162.len(), 164);
    assert_eq!(enc162[0], 127);
    assert_eq!(enc162[129], 33);
    assert_eq!(packbits_decode(&enc162), raw162);

    // 162 identical bytes -> 128 repeat (0x81, 0xAA) + 34 repeat (0xDF, 0xAA) = 4 bytes.
    let repeat162 = vec![0xAA_u8; 162];
    let enc_rep = packbits_encode(&repeat162);
    assert_eq!(enc_rep, vec![0x81, 0xAA, 0xDF, 0xAA]);
    assert_eq!(packbits_decode(&enc_rep), repeat162);
}

#[test]
fn ql600_and_ql800_forbid_compression_zero_line_and_emit_model_specific_framing() {
    let media_62 = find_media(&QL_600, "62").unwrap();
    let png = make_gray_png(150, 696, &[(0, 0, 0)]);

    // QL-600: 200B invalidate, NO ESC i !, NO M, NO Z, MUST append ESC i a FF at job end.
    let job600 = encode_job(&QL_600, &[&png], media_62, &QlPrintOptions::default()).unwrap();
    let p = &job600.pages[0];
    assert!(p[..200].iter().all(|&b| b == 0));
    assert_eq!(&p[200..202], &[0x1B, 0x40]);
    assert_eq!(&p[202..206], &[0x1B, 0x69, 0x61, 0x01]);
    // Immediately followed by ESC i z (no ESC i !).
    assert_eq!(&p[206..209], &[0x1B, 0x69, 0x7A]);
    // After ESC i d (margin 35 = 0x23 0x00), raster g 00 5A starts immediately (no M command).
    assert_eq!(&p[231..236], &[0x1B, 0x69, 0x64, 0x23, 0x00]);
    assert_eq!(&p[236..239], &[0x67, 0x00, 90]);
    // Ends with 0x1A followed by ESC i a FF.
    assert_eq!(&p[p.len() - 5..], &[0x1A, 0x1B, 0x69, 0x61, 0xFF]);

    // QL-600 rejects TIFF compression and disabling auto_status_notify.
    assert!(
        encode_job(
            &QL_600,
            &[&png],
            media_62,
            &QlPrintOptions {
                compression: QlCompression::Tiff,
                ..QlPrintOptions::default()
            }
        )
        .is_err()
    );
    assert!(
        encode_job(
            &QL_600,
            &[&png],
            media_62,
            &QlPrintOptions {
                auto_status_notify: false,
                ..QlPrintOptions::default()
            }
        )
        .is_err()
    );

    // QL-800: 400B invalidate, emits ESC i ! 00, NO M, NO Z, NO ESC i a FF by default.
    let job800 = encode_job(&QL_800, &[&png], media_62, &QlPrintOptions::default()).unwrap();
    let p800 = &job800.pages[0];
    assert!(p800[..400].iter().all(|&b| b == 0));
    assert_eq!(&p800[400..402], &[0x1B, 0x40]);
    assert_eq!(&p800[402..406], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(&p800[406..410], &[0x1B, 0x69, 0x21, 0x00]);
    assert_eq!(&p800[410..413], &[0x1B, 0x69, 0x7A]);
    // No M command before first raster line.
    assert_eq!(&p800[435..440], &[0x1B, 0x69, 0x64, 0x23, 0x00]);
    assert_eq!(&p800[440..443], &[0x67, 0x00, 90]);
    assert_eq!(p800.last(), Some(&0x1A));
    // QL-800 rejects TIFF compression.
    assert!(
        encode_job(
            &QL_800,
            &[&png],
            media_62,
            &QlPrintOptions {
                compression: QlCompression::Tiff,
                ..QlPrintOptions::default()
            }
        )
        .is_err()
    );
}

#[test]
fn compression_and_zero_lines_work_on_ql810w_and_ql1110nwb() {
    let media_12 = find_media(&QL_810W, "12").unwrap();
    // 150 lines: only line 0 has a dot at y=0 (pin = right_margin(29) + 0 = 29 -> byte 3, bit 2 = 0x04).
    // Lines 1..150 are completely blank -> 149 single-byte Z (0x5A) commands.
    let png = make_gray_png(150, 106, &[(0, 0, 0)]);
    let opts = QlPrintOptions {
        compression: QlCompression::Tiff,
        quality_priority: true,
        ..QlPrintOptions::default()
    };
    let job = encode_job(&QL_810W, &[&png], media_12, &opts).unwrap();
    let planned = plan_job(&QL_810W, &[(150, 106, png.len())], &[0], media_12, &opts).unwrap();
    assert!(!planned.exact_size);
    assert!(job.encoded_bytes <= planned.encoded_bytes);

    let p = &job.pages[0];
    // Offset 400 (inv) + 2 (ESC @) + 4 (ESC i a) + 4 (ESC i !) = 410 -> ESC i z.
    assert_eq!(p[413], 0xC6); // PI_RECOVER | PI_QUALITY | PI_WIDTH | PI_KIND
    // M 02 at offset 440..442.
    assert_eq!(&p[440..442], &[0x4D, 0x02]);
    // Line 0 is `g 00 <len> <packbits>` decoding to 90 bytes with bit 29 set.
    assert_eq!(&p[442..444], &[0x67, 0x00]);
    let packed_len = usize::from(p[444]);
    let decoded = packbits_decode(&p[445..445 + packed_len]);
    assert_eq!(decoded.len(), 90);
    assert_eq!(decoded[3], 0x04); // pin 29 = byte 3, bit (7 - 5) = 0x04
    assert_eq!(decoded.iter().map(|b| b.count_ones()).sum::<u32>(), 1);
    // Remaining 149 lines are 0x5A, followed by 0x1A.
    let zeros_start = 445 + packed_len;
    assert_eq!(p.len(), zeros_start + 149 + 1);
    assert!(p[zeros_start..zeros_start + 149].iter().all(|&b| b == 0x5A));
    assert_eq!(p.last(), Some(&0x1A));
}

#[test]
fn right_aligned_pins_and_software_mirror_are_exact() {
    // QL-1100 12 mm continuous: left=1116, print=106, right=74 (sum=1296, 162 bytes).
    let media_12 = find_media(&QL_1100, "12").unwrap();
    // Put a dot at (x=0, y=0) and (x=300, y=105).
    let png = make_gray_png(301, 106, &[(0, 0, 0), (300, 105, 0)]);
    let normal = encode_job(&QL_1100, &[&png], media_12, &QlPrintOptions::default()).unwrap();
    let mirrored = encode_job(
        &QL_1100,
        &[&png],
        media_12,
        &QlPrintOptions {
            mirror: true,
            ..QlPrintOptions::default()
        },
    )
    .unwrap();
    // Mirror MUST NOT set ESC i M bit 7 (0x80).
    let m_offset = 350 + 2 + 4 + 4 + 13; // 373
    assert_eq!(
        &mirrored.pages[0][m_offset..m_offset + 4],
        &[0x1B, 0x69, 0x4D, 0x40]
    );

    let raster_start = 350 + 2 + 4 + 4 + 13 + 4 + 4 + 4 + 5 + 2; // 392
    let line_stride = 3 + 162;
    // Normal line 0: pin = 74 + 0 = 74 -> byte 9 (74/8=9), bit 74%8=2 -> 0x80 >> 2 = 0x20.
    let norm_line0 = &normal.pages[0][raster_start + 3..raster_start + line_stride];
    assert_eq!(norm_line0[9], 0x20);
    assert_eq!(norm_line0.iter().map(|b| b.count_ones()).sum::<u32>(), 1);
    // Normal line 300: pin = 74 + 105 = 179 -> byte 22 (179/8=22), bit 179%8=3 -> 0x80 >> 3 = 0x10.
    let norm_line300 =
        &normal.pages[0][raster_start + 300 * line_stride + 3..raster_start + 301 * line_stride];
    assert_eq!(norm_line300[22], 0x10);
    // Mirrored reverses x: line 0 gets (x=300, y=105), line 300 gets (x=0, y=0).
    let mir_line0 = &mirrored.pages[0][raster_start + 3..raster_start + line_stride];
    let mir_line300 =
        &mirrored.pages[0][raster_start + 300 * line_stride + 3..raster_start + 301 * line_stride];
    assert_eq!(mir_line0, norm_line300);
    assert_eq!(mir_line300, norm_line0);
}

#[test]
fn multi_page_copies_and_cut_every_n_follow_ql_wire_format() {
    let media_29x90 = find_media(&QL_820NWB, "29x90").unwrap();
    let png = make_gray_png(991, 306, &[(10, 10, 0)]);
    let opts = QlPrintOptions {
        auto_cut: true,
        cut_every: 2,
        cut_at_end: true,
        copies: 3,
        ..QlPrintOptions::default()
    };
    let job = encode_job(&QL_820NWB, &[&png], media_29x90, &opts).unwrap();
    let planned = plan_job(
        &QL_820NWB,
        &[(991, 306, png.len())],
        &[0],
        media_29x90,
        &opts,
    )
    .unwrap();
    assert!(planned.exact_size);
    assert_eq!(planned.encoded_bytes, job.encoded_bytes);
    assert_eq!(planned.cut_after, vec![false, true, true]);
    assert_eq!(job.cut_after, planned.cut_after);
    assert_eq!(job.pages.len(), 3);

    // Page 0 has 400B invalidate + ESC @, n9=0, ESC i A 02, ends with 0x0C.
    assert!(job.pages[0][..400].iter().all(|&b| b == 0));
    assert_eq!(&job.pages[0][400..402], &[0x1B, 0x40]);
    assert_eq!(job.pages[0][410 + 11], 0x00); // n9 = starting page
    assert_eq!(&job.pages[0][427..431], &[0x1B, 0x69, 0x41, 0x02]); // cut every 2
    assert_eq!(job.pages[0].last(), Some(&0x0C));

    // Page 1 has NO invalidate/ESC @, starts with ESC i a 01, n9=1, ends with 0x0C.
    assert_eq!(&job.pages[1][..4], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(job.pages[1][8 + 11], 0x01); // n9 = other pages
    assert_eq!(job.pages[1].last(), Some(&0x0C));

    // Page 2 has n9=1 and ends with 0x1A.
    assert_eq!(job.pages[2][8 + 11], 0x01);
    assert_eq!(job.pages[2].last(), Some(&0x1A));

    // When auto_cut is disabled, ESC i M is 0x00 and ESC i A is omitted; cut_at_end=false sets ESC i K 0x00.
    let no_cut = QlPrintOptions {
        auto_cut: false,
        cut_at_end: false,
        ..QlPrintOptions::default()
    };
    let job_nc = encode_job(&QL_820NWB, &[&png], media_29x90, &no_cut).unwrap();
    let plan_nc = plan_job(
        &QL_820NWB,
        &[(991, 306, png.len())],
        &[0],
        media_29x90,
        &no_cut,
    )
    .unwrap();
    assert_eq!(plan_nc.encoded_bytes, job_nc.encoded_bytes);
    assert_eq!(job_nc.cut_after, vec![false]);
    // 400 + 2 + 4 + 4 + 13 = 423 -> ESC i M 00, then immediately ESC i K 00 (no ESC i A).
    assert_eq!(&job_nc.pages[0][423..427], &[0x1B, 0x69, 0x4D, 0x00]);
    assert_eq!(&job_nc.pages[0][427..431], &[0x1B, 0x69, 0x4B, 0x00]);
}

#[test]
fn two_color_black_red_encoding_and_restrictions_match_ql8xx_spec() {
    let media_62 = find_media(&QL_800, "62").unwrap();
    // Line 0: black dot at y=0 (pin 12 -> byte 1, bit 4 -> 0x08), red dot at y=1 (pin 13 -> byte 1, bit 5 -> 0x04),
    // transparent red at y=2 -> composites to white (neither).
    let png = make_rgba_png(
        150,
        696,
        &[
            (0, 0, [0, 0, 0, 255]),
            (0, 1, [255, 0, 0, 255]),
            (0, 2, [255, 0, 0, 0]),
        ],
    );
    let opts = QlPrintOptions {
        two_color: true,
        ..QlPrintOptions::default()
    };
    // Uncompressed on QL-800: 186 bytes per raster line (`77 01 5A <90B> 77 02 5A <90B>`),
    // and ESC i z raster count is still 150 (186B pair counts as 1 line).
    let job = encode_job(&QL_800, &[&png], media_62, &opts).unwrap();
    let planned = plan_job(&QL_800, &[(150, 696, png.len())], &[0], media_62, &opts).unwrap();
    assert_eq!(planned.encoded_bytes, job.encoded_bytes);
    let p = &job.pages[0];
    // ESC i z at 410..423: n5..n8 == 150u32 LE.
    assert_eq!(&p[417..421], &150_u32.to_le_bytes());
    // ESC i K at 431..435: bit 0 (two-color) | bit 3 (cut at end) = 0x09.
    assert_eq!(&p[431..435], &[0x1B, 0x69, 0x4B, 0x09]);
    // Raster starts at 440 (no M command on QL-800).
    let r0 = 440;
    assert_eq!(&p[r0..r0 + 3], &[0x77, 0x01, 90]);
    let bk = &p[r0 + 3..r0 + 93];
    assert_eq!(&p[r0 + 93..r0 + 96], &[0x77, 0x02, 90]);
    let rd = &p[r0 + 96..r0 + 186];
    assert_eq!(bk[1], 0x08);
    assert_eq!(rd[1], 0x04);
    // Mutual exclusion: no bit is set in both black and red planes.
    assert!(bk.iter().zip(rd).all(|(&a, &b)| a & b == 0));

    // Compressed two-color on QL-820NWB uses `w 01` and `w 02` (never `Z`).
    let opts_tiff = QlPrintOptions {
        two_color: true,
        compression: QlCompression::Tiff,
        ..QlPrintOptions::default()
    };
    let job_c = encode_job(&QL_820NWB, &[&png], media_62, &opts_tiff).unwrap();
    let pc = &job_c.pages[0];
    // M 02 at 440..442, then line 0 starts with 0x77 0x01.
    assert_eq!(&pc[440..442], &[0x4D, 0x02]);
    let mut cursor = 442;
    let mut pairs = 0;
    while cursor < pc.len() - 1 {
        assert_eq!(&pc[cursor..cursor + 2], &[0x77, 0x01]);
        let bk_len = usize::from(pc[cursor + 2]);
        let bk_dec = packbits_decode(&pc[cursor + 3..cursor + 3 + bk_len]);
        assert_eq!(bk_dec.len(), 90);
        cursor += 3 + bk_len;
        assert_eq!(&pc[cursor..cursor + 2], &[0x77, 0x02]);
        let rd_len = usize::from(pc[cursor + 2]);
        let rd_dec = packbits_decode(&pc[cursor + 3..cursor + 3 + rd_len]);
        assert_eq!(rd_dec.len(), 90);
        cursor += 3 + rd_len;
        pairs += 1;
    }
    assert_eq!(pairs, 150);

    // Rejections for two-color mode:
    // - non-QL-8xx models (QL-600, QL-1100)
    assert!(encode_job(&QL_600, &[&png], media_62, &opts).is_err());
    let media_1100_62 = find_media(&QL_1100, "62").unwrap();
    assert!(encode_job(&QL_1100, &[&png], media_1100_62, &opts).is_err());
    // - non-62mm roll or die-cut label
    let media_29 = find_media(&QL_800, "29").unwrap();
    assert!(opts.validate(&QL_800, media_29).is_err());
    let media_die = find_media(&QL_800, "62x100").unwrap();
    assert!(opts.validate(&QL_800, media_die).is_err());
    // - quality_priority or high_resolution combined with two_color
    assert!(
        QlPrintOptions {
            two_color: true,
            quality_priority: true,
            ..QlPrintOptions::default()
        }
        .validate(&QL_800, media_62)
        .is_err()
    );
    assert!(
        QlPrintOptions {
            two_color: true,
            resolution: QlResolution::HighResolution,
            ..QlPrintOptions::default()
        }
        .validate(&QL_800, media_62)
        .is_err()
    );
}

#[test]
fn high_resolution_works_on_ql600_8xx_and_is_rejected_on_ql11xx() {
    let media_62_800 = find_media(&QL_800, "62").unwrap();
    let hi_opts = QlPrintOptions {
        resolution: QlResolution::HighResolution,
        ..QlPrintOptions::default()
    };
    // High-res continuous defaults margin to 70 dots (3 mm @ 600 dpi) and min length to 300 dots.
    assert_eq!(
        hi_opts.resolved_margin_dots(&QL_800, media_62_800).unwrap(),
        70
    );
    assert_eq!(
        hi_opts.raster_limits(&QL_800, media_62_800).unwrap(),
        (300, 23_482)
    );
    let png = make_gray_png(300, 696, &[]);
    let job = encode_job(&QL_800, &[&png], media_62_800, &hi_opts).unwrap();
    // ESC i K = 0x40 (high res) | 0x08 (cut at end) = 0x48; ESC i d = 70 (0x46 0x00).
    assert_eq!(&job.pages[0][431..435], &[0x1B, 0x69, 0x4B, 0x48]);
    assert_eq!(&job.pages[0][435..440], &[0x1B, 0x69, 0x64, 0x46, 0x00]);

    // Die-cut in high-res doubles printable raster length and keeps ESC i d = 0.
    let die_12 = find_media(&QL_600, "12dia").unwrap();
    assert_eq!(hi_opts.raster_limits(&QL_600, die_12).unwrap(), (188, 188));
    assert_eq!(hi_opts.resolved_margin_dots(&QL_600, die_12).unwrap(), 0);

    // Non-zero margin on die-cut is rejected.
    assert!(
        QlPrintOptions {
            margin_dots: Some(35),
            ..QlPrintOptions::default()
        }
        .validate(&QL_600, die_12)
        .is_err()
    );

    // QL-1060N/11xx reject HighResolution 300x600.
    for model in [&QL_1060N, &QL_1100, &QL_1110NWB, &QL_1115NWB] {
        let m62 = find_media(model, "62").unwrap();
        assert!(hi_opts.validate(model, m62).is_err(), "{}", model.name);
    }
}

#[test]
fn legacy_ql_models_follow_command_mode_compression_and_12dia_margin_rules() {
    // QL-700 omits ESC i a 01, ESC i !, and M; 12dia requires 35-dot margin at 300 dpi.
    let m62 = find_media(&QL_700, "62").unwrap();
    let png62 = make_gray_png(150, 696, &[(0, 0, 0)]);
    let job700 = encode_job(&QL_700, &[&png62], m62, &QlPrintOptions::default()).unwrap();
    let p700 = &job700.pages[0];
    assert_eq!(&p700[200..202], &[0x1B, 0x40]);
    assert_eq!(&p700[202..205], &[0x1B, 0x69, 0x7A]); // Directly ESC i z without ESC i a 01
    assert_eq!(*p700.last().unwrap(), 0x1A);
    let m12dia = find_media(&QL_700, "12dia").unwrap();
    assert_eq!(
        QlPrintOptions::default()
            .resolved_margin_dots(&QL_700, m12dia)
            .unwrap(),
        35
    );
    // QL-720NW supports TIFF compression and omits ESC i ! and ESC i a FF.
    let job720 = encode_job(
        &QL_720NW,
        &[&png62],
        m62,
        &QlPrintOptions {
            compression: QlCompression::Tiff,
            ..QlPrintOptions::default()
        },
    )
    .unwrap();
    assert_eq!(&job720.pages[0][202..206], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(&job720.pages[0][206..209], &[0x1B, 0x69, 0x7A]);
    assert_eq!(*job720.pages[0].last().unwrap(), 0x1A);
    // QL-1060N supports 102 mm but rejects 103 mm.
    assert!(find_media(&QL_1060N, "102").is_ok());
    assert!(find_media(&QL_1060N, "103").is_err());
}
