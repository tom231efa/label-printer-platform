//! Unit tests for the 54-model catalog, paper tables, TIFF PackBits compression, and all three
//! Brother TD / RJ family encoders (`td-g-2000`, `td-g-modern`, `rj-g`).
use super::{
    cancel_command, codec_rj, codec_td2000, codec_tdmodern, encode_job,
    media::{MEDIA_COMMAND_LEN, MEDIA_COMMAND_PREFIX, MediaInfoInput, MediaSensorMode},
    models::{
        AutoStatusModeSupport, BLE_GROUP_A_SERVICE_UUID, BROTHER_USB_VID, CancelCommand,
        TdRjFamily, all_aliases, all_models, find_alias, find_by_status_code, find_model,
    },
    papers::{find_paper, papers_for_model},
    plan_job,
    raster::{AutoStatusMode, CompressionMode, TdRjPrintOptions, compress_packbits},
};
use image::{ImageBuffer, ImageFormat, Luma};
use std::{collections::HashSet, io::Cursor};

fn make_png(width: u32, height: u32, pattern: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let img = ImageBuffer::from_fn(width, height, |x, y| Luma([pattern(x, y)]));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[test]
fn catalog_contains_61_unique_models_3_aliases_and_valid_paper_tables() {
    let models = all_models();
    assert_eq!(models.len(), 61);
    assert_eq!(
        models
            .iter()
            .filter(|m| m.family == TdRjFamily::TdG2000)
            .count(),
        8
    );
    assert_eq!(
        models
            .iter()
            .filter(|m| m.family == TdRjFamily::TdG4000)
            .count(),
        2
    );
    assert_eq!(
        models
            .iter()
            .filter(|m| m.family == TdRjFamily::TdGModern)
            .count(),
        30
    );
    assert_eq!(
        models
            .iter()
            .filter(|m| m.family == TdRjFamily::RjG)
            .count(),
        21
    );
    assert_eq!(all_aliases().len(), 3);

    // Every confirmed alias resolves to its exact base model.
    assert_eq!(
        find_model("Brother TD-2020A").unwrap().short_name,
        "TD-2020"
    );
    assert_eq!(find_model("TD-4420DNFC").unwrap().short_name, "TD-4420DN");
    assert_eq!(
        find_model("TD-4550DNWBFC").unwrap().short_name,
        "TD-4550DNWB"
    );
    assert_eq!(find_alias("TD-2020A").unwrap().model_code, 0x33);

    let mut codes = HashSet::new();
    let mut names = HashSet::new();
    let mut ble_count = 0;

    for model in models {
        assert!(
            names.insert(model.short_name),
            "duplicate {}",
            model.short_name
        );
        assert!(
            codes.insert((model.series_code, model.model_code)),
            "duplicate code {:02X}/{:02X}",
            model.series_code,
            model.model_code
        );
        assert_eq!(
            find_by_status_code(model.series_code, model.model_code),
            Some(model)
        );
        assert_eq!(model.head_pins, model.bytes_per_raster_line * 8);
        assert_eq!(model.identifiers.usb.vid, BROTHER_USB_VID);
        assert!(
            model.identifiers.usb.pid.is_some(),
            "{} must have a verified USB PID",
            model.short_name
        );
        if model.connections.ble {
            ble_count += 1;
            assert_eq!(
                model.identifiers.ble.unwrap().service_uuid,
                BLE_GROUP_A_SERVICE_UUID
            );
        } else {
            assert!(model.identifiers.ble.is_none());
        }

        let papers = papers_for_model(model);
        assert!(!papers.is_empty(), "{}", model.short_name);
        for p in papers {
            assert_ne!(
                p.paper_id, 472,
                "placeholder leaked into {}",
                model.short_name
            );
            assert_eq!(
                p.pin_offset_left + p.printable_pins + p.pin_offset_right,
                model.head_pins,
                "{} paper {}",
                model.short_name,
                p.paper_id
            );
            if p.sensor_mode == MediaSensorMode::DieCut {
                assert!(
                    u32::from(p.printable_length_dots) >= model.limits.min_raster_lines,
                    "{} paper {}",
                    model.short_name,
                    p.paper_id
                );
            }
        }
    }
    assert_eq!(ble_count, 22);
}

#[test]
fn packbits_splits_160_byte_incompressible_lines_without_emitting_invalid_header() {
    // Alternating non-repeating 160-byte line (TD-45xx 300 dpi): naive PackBits fallback
    // with a single count byte 159 (0x9F) would be decoded as a negative repeat run!
    let line: Vec<u8> = (0..160_u8)
        .map(|i| i.wrapping_mul(37).wrapping_add(1))
        .collect();
    let packed = compress_packbits(&line);
    assert_eq!(packed.len(), 162);
    assert_eq!(packed[0], 127); // 128 literal bytes
    assert_eq!(&packed[1..129], &line[..128]);
    assert_eq!(packed[129], 31); // 32 literal bytes
    assert_eq!(&packed[130..162], &line[128..160]);

    // Uniform line compresses to 2 bytes: (-159 -> split 128 + 32).
    let repeat = vec![0xAA_u8; 160];
    let packed_rep = compress_packbits(&repeat);
    assert_eq!(
        packed_rep,
        vec![(-127_i8) as u8, 0xAA, (-31_i8) as u8, 0xAA]
    );
}

#[test]
fn td2000_encoder_matches_official_wire_format_and_rejects_unsupported_options() {
    // Official Raster Command Reference TD-2000 v1.01 p.5: 58 mm continuous 300 dpi,
    // 266 (0x010A) lines, quality priority enabled -> ESC i z = 1B 69 7A C6 0A 3A 00 0A 01 00 00 00 00.
    let td2130 = find_model("TD-2130N").unwrap();
    let png_300 = make_png(266, 648, |x, _| if x == 0 { 0 } else { 255 });
    let mut opts_300 = TdRjPrintOptions::with_media(MediaInfoInput::OmitUnchanged {
        sensor_mode: MediaSensorMode::Continuous,
        width_mm: 58,
        length_mm: 0,
        printable_pins: 648,
        pin_offset_right: 12,
    });
    opts_300.margin_dots = 35;
    opts_300.quality_priority = true;
    opts_300.rotate_180 = true;
    opts_300.peeler = true;
    let job_300 = encode_job(td2130, &[&png_300], &opts_300).unwrap();
    assert!(job_300.job_trailer.is_empty());
    let p0 = &job_300.pages[0];
    assert!(p0[..200].iter().all(|&b| b == 0));
    assert_eq!(&p0[200..202], &[0x1B, 0x40]);
    assert_eq!(&p0[202..206], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(
        &p0[206..219],
        &[
            0x1B, 0x69, 0x7A, 0xC6, 0x0A, 0x3A, 0x00, 0x0A, 0x01, 0x00, 0x00, 0x00, 0x00
        ]
    );
    // ESC i M: bit 3 (0x08 rotate) | bit 4 (0x10 peeler) = 0x18.
    assert_eq!(&p0[219..223], &[0x1B, 0x69, 0x4D, 0x18]);
    assert_eq!(&p0[223..228], &[0x1B, 0x69, 0x64, 0x23, 0x00]);
    assert_eq!(&p0[228..230], &[0x4D, 0x02]);
    assert_eq!(*p0.last().unwrap(), 0x1A);
    // Strictly no ESC i !, ESC i A, ESC i K, ESC i w, or ESC i a FF.
    assert!(find_subslice(p0, &[0x1B, 0x69, 0x21]).is_none());
    assert!(find_subslice(p0, &[0x1B, 0x69, 0x41]).is_none());
    assert!(find_subslice(p0, &[0x1B, 0x69, 0x4B]).is_none());
    assert!(find_subslice(p0, &[0x1B, 0x69, 0x77]).is_none());
    assert!(find_subslice(&job_300.to_bytes(), &[0x1B, 0x69, 0x61, 0xFF]).is_none());
    assert_eq!(cancel_command(td2130), &[0x1B, 0x40]);

    // 203 dpi TD-2120N: die-cut 51x26mm multi-page uncompressed vs plan_job exact parity.
    let td2120 = find_model("TD-2120N").unwrap();
    let png_203 = make_png(157, 382, |x, y| if x == 10 && y == 0 { 0 } else { 255 });
    let mut opts_203 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    opts_203.compression = CompressionMode::Uncompressed;
    opts_203.copies = 2;
    let plan = plan_job(td2120, &[(157, 382, png_203.len())], &[0], &opts_203).unwrap();
    let job = encode_job(td2120, &[&png_203], &opts_203).unwrap();
    assert_eq!(plan.page_count, 2);
    assert_eq!(plan.max_encoded_bytes, job.encoded_bytes);
    assert!(plan.emits_media_command);
    assert!(!plan.emits_mode_restore_trailer);
    assert_eq!(
        find_subslice(&job.pages[0], &MEDIA_COMMAND_PREFIX),
        Some(206)
    );
    assert!(find_subslice(&job.pages[1], &MEDIA_COMMAND_PREFIX).is_none());
    assert_eq!(*job.pages[0].last().unwrap(), 0x0C);
    assert_eq!(*job.pages[1].last().unwrap(), 0x1A);
    // Uncompressed page 1 must emit `g 00 38` (56B) for every line and never emit `Z` (0x5A) as a line.
    let raster_start = 4 + 13 + 4 + 5 + 2;
    assert_eq!(
        &job.pages[1][raster_start..raster_start + 3],
        &[0x67, 0x00, 56]
    );
    assert_eq!(job.pages[1].len(), raster_start + 157 * (3 + 56) + 1);

    // Rejections on td-g-2000.
    let td2020 = find_model("TD-2020").unwrap();
    let mut bad = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    bad.auto_cut = true;
    assert!(encode_job(td2020, &[&png_203], &bad).is_err());
    bad.auto_cut = false;
    bad.peeler = true; // TD-2020 has no peeler option
    assert!(encode_job(td2020, &[&png_203], &bad).is_err());
    bad.peeler = false;
    bad.wait_tenths_sec = 5;
    assert!(encode_job(td2120, &[&png_203], &bad).is_err());
    bad.wait_tenths_sec = 0;
    bad.auto_status = Some(AutoStatusMode::Notify);
    assert!(encode_job(td2120, &[&png_203], &bad).is_err());
    bad.auto_status = None;
    bad.margin_dots = 24; // non-zero margin on die-cut rejected
    assert!(encode_job(td2120, &[&png_203], &bad).is_err());
    // Wrong family codec rejects td-g-2000 model.
    assert!(codec_tdmodern::encode_job(td2120, &[&png_203], &opts_203).is_err());
}

#[test]
fn td_modern_encoder_matches_official_wire_format_and_hardware_gates() {
    // Official Raster Command Reference TD-23xxD v1.00 p.5: 51x26mm 300dpi (230 = 0xE6 lines)
    // ESC i z = 1B 69 7A 8E 0B 33 1A E6 00 00 00 00 00, 661B invalidate, ESC i ! 00, ESC i a FF.
    let td2320_300 = find_model("TD-2320D (300 dpi)").unwrap();
    let png = make_png(230, 563, |x, y| if x == 0 && y == 10 { 0 } else { 255 });
    let mut opts = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    opts.auto_cut = true;
    opts.cut_every = 2;
    opts.cut_at_end = false;
    opts.wait_tenths_sec = 10;
    opts.copies = 3;
    let plan = plan_job(td2320_300, &[(230, 563, png.len())], &[0], &opts).unwrap();
    let job = encode_job(td2320_300, &[&png], &opts).unwrap();
    assert_eq!(plan.page_count, 3);
    assert_eq!(plan.cut_after, vec![false, true, false]);
    assert_eq!(job.cut_after, vec![false, true, false]);
    assert!(job.encoded_bytes <= plan.max_encoded_bytes);
    assert!(plan.emits_mode_restore_trailer);
    assert_eq!(job.job_trailer, vec![0x1B, 0x69, 0x61, 0xFF]);
    assert_eq!(cancel_command(td2320_300), CancelCommand::EscICan.bytes());

    let p0 = &job.pages[0];
    assert!(p0[..661].iter().all(|&b| b == 0));
    assert_eq!(&p0[661..663], &[0x1B, 0x40]);
    assert_eq!(&p0[663..667], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(&p0[667..671], &[0x1B, 0x69, 0x21, 0x00]); // Notify override from factory 01
    assert_eq!(&p0[671..676], &MEDIA_COMMAND_PREFIX);
    let after_media = 671 + MEDIA_COMMAND_LEN;
    assert_eq!(
        &p0[after_media..after_media + 13],
        &[
            0x1B, 0x69, 0x7A, 0x8E, 0x0B, 0x33, 0x1A, 0xE6, 0x00, 0x00, 0x00, 0x00, 0x00
        ]
    );
    assert_eq!(
        &p0[after_media + 13..after_media + 17],
        &[0x1B, 0x69, 0x4D, 0x40]
    ); // Auto cut
    assert_eq!(
        &p0[after_media + 17..after_media + 21],
        &[0x1B, 0x69, 0x41, 0x02]
    ); // Cut every 2
    assert_eq!(
        &p0[after_media + 21..after_media + 25],
        &[0x1B, 0x69, 0x4B, 0x00]
    ); // Cut at end=0
    assert_eq!(
        &p0[after_media + 25..after_media + 29],
        &[0x1B, 0x69, 0x77, 0x0A]
    ); // Wait 1.0s
    assert_eq!(
        &p0[after_media + 29..after_media + 34],
        &[0x1B, 0x69, 0x64, 0x00, 0x00]
    );
    assert_eq!(&p0[after_media + 34..after_media + 36], &[0x4D, 0x02]);
    // Blank lines compress to `Z` (0x5A).
    assert!(p0[after_media + 36..].contains(&0x5A));
    assert_eq!(*job.pages[0].last().unwrap(), 0x0C);
    assert_eq!(*job.pages[1].last().unwrap(), 0x0C);
    assert_eq!(*job.pages[2].last().unwrap(), 0x1A);
    // Page 2 has n9 = 1 and omits 132B media block.
    assert_eq!(job.pages[1][4 + 4 + 11], 0x01);

    // TD-4550DNWB (Gen1, 350B invalidate) 102x152mm die-cut with 752 lines (TD-4000D v1.03 p.5).
    let td4550 = find_model("TD-4550DNWB").unwrap();
    let png_4550 = make_png(752, 1164, |_, _| 255);
    let opts_4550 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(420));
    let job_4550 = encode_job(td4550, &[&png_4550], &opts_4550).unwrap();
    assert!(job_4550.pages[0][..350].iter().all(|&b| b == 0));
    assert_eq!(&job_4550.pages[0][350..352], &[0x1B, 0x40]);
    let z_pos = 350 + 2 + 4 + 4 + MEDIA_COMMAND_LEN;
    assert_eq!(
        &job_4550.pages[0][z_pos..z_pos + 13],
        &[
            0x1B, 0x69, 0x7A, 0x8E, 0x0B, 0x66, 0x98, 0xF0, 0x02, 0x00, 0x00, 0x00, 0x00
        ]
    );

    // Hardware gates: TD-2310D rejects auto_cut and peeler; linerless rejects peeler and die-cut;
    // all td-g-modern reject rotate_180 and quality_priority; short labels rejected for cutter/peeler.
    let td2310 = find_model("TD-2310D (203 dpi)").unwrap();
    let png_203 = make_png(156, 382, |_, _| 255);
    let mut bad_2310 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    bad_2310.auto_cut = true;
    assert!(encode_job(td2310, &[&png_203], &bad_2310).is_err());
    bad_2310.auto_cut = false;
    bad_2310.peeler = true;
    assert!(encode_job(td2310, &[&png_203], &bad_2310).is_err());

    let td4555f = find_model("TD-4555DNWBF").unwrap();
    let png_linerless = make_png(300, 1216, |_, _| 255);
    let mut opts_f = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(481));
    opts_f.auto_cut = true;
    assert!(encode_job(td4555f, &[&png_linerless], &opts_f).is_ok());
    opts_f.auto_cut = false;
    opts_f.peeler = true;
    assert!(encode_job(td4555f, &[&png_linerless], &opts_f).is_err());
    // Reject cutter when continuous length (with 0 margin) < 236 dots on 300 dpi TD-23xxD,
    // and when custom die-cut physical length < 20.0 mm (236 dots).
    let png_short_cont = make_png(200, 648, |_, _| 255);
    let mut short_cut = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(426));
    short_cut.margin_dots = 0;
    short_cut.auto_cut = true;
    assert!(encode_job(td2320_300, &[&png_short_cont], &short_cut).is_err());
    let mut short_die =
        TdRjPrintOptions::with_media(MediaInfoInput::Custom(super::media::MediaBlockParams {
            sensor_mode: MediaSensorMode::DieCut,
            width_mm: 50.0,
            length_mm: 18.0,
            top_margin_mm: 3.0,
            bottom_margin_mm: 3.0,
            left_margin_mm: 1.5,
            right_margin_mm: 1.5,
            gap_mm: 3.0,
            mark_offset_mm: 0.0,
            mark_height_mm: 0.0,
        }));
    short_die.auto_cut = true;
    let png_short_die = make_png(140, 554, |_, _| 255);
    assert!(encode_job(td2320_300, &[&png_short_die], &short_die).is_err());
    // Reject rotate_180 and quality_priority on td-g-modern.
    let mut rot = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    rot.rotate_180 = true;
    assert!(encode_job(td2320_300, &[&png], &rot).is_err());
    rot.rotate_180 = false;
    rot.quality_priority = true;
    assert!(encode_job(td2320_300, &[&png], &rot).is_err());
    // Wrong family codec rejected.
    assert!(codec_td2000::encode_job(td2320_300, &[&png], &opts_4550).is_err());
}

#[test]
fn rj_encoder_handles_recovery_flag_trap_split_defaults_and_option_gates() {
    // RJ-3250WB (350B inv, ESC i ! factory 01, peeler+wait supported, n1 & 0x80 MUST be 0).
    let rj3250 = find_model("RJ-3250WB").unwrap();
    assert_eq!(
        rj3250.capabilities.auto_status_cmd,
        AutoStatusModeSupport::Supported {
            factory_default_notify: false
        }
    );
    let png_3250 = make_png(156, 382, |x, y| if x == 0 && y == 0 { 0 } else { 255 });
    let mut opts_3250 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    opts_3250.peeler = true;
    opts_3250.rotate_180 = true;
    opts_3250.wait_tenths_sec = 5;
    let job_3250 = encode_job(rj3250, &[&png_3250], &opts_3250).unwrap();
    let p0 = &job_3250.pages[0];
    assert!(p0[..350].iter().all(|&b| b == 0));
    assert_eq!(&p0[350..352], &[0x1B, 0x40]);
    assert_eq!(&p0[352..356], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(&p0[356..360], &[0x1B, 0x69, 0x21, 0x00]); // Explicitly enable notifications
    let z_pos = 360 + MEDIA_COMMAND_LEN;
    assert_eq!(&p0[z_pos..z_pos + 3], &[0x1B, 0x69, 0x7A]);
    // Critical RJ-32xx/42xx rule: bit 7 (0x80) MUST be 0 so notifications are not suppressed!
    assert_eq!(p0[z_pos + 3] & 0x80, 0x00);
    assert_eq!(p0[z_pos + 3], 0x0E); // media_type | width | length
    assert_eq!(&p0[z_pos + 13..z_pos + 17], &[0x1B, 0x69, 0x4D, 0x18]); // rotate + peeler
    assert_eq!(&p0[z_pos + 17..z_pos + 21], &[0x1B, 0x69, 0x77, 0x05]); // wait 0.5s
    assert_eq!(job_3250.job_trailer, vec![0x1B, 0x69, 0x61, 0xFF]);
    assert_eq!(cancel_command(rj3250), &[0x1B, 0x69, 0x18]);

    // RJ-4230B (350B inv, ESC i ! factory 00, NO peeler, NO wait, n1 & 0x80 == 0).
    let rj4230 = find_model("RJ-4230B").unwrap();
    assert_eq!(
        rj4230.capabilities.auto_status_cmd,
        AutoStatusModeSupport::Supported {
            factory_default_notify: true
        }
    );
    let png_4230 = make_png(200, 576, |_, _| 255);
    let mut opts_4230 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(441));
    opts_4230.margin_dots = 24;
    let job_4230 = encode_job(rj4230, &[&png_4230], &opts_4230).unwrap();
    let z_4230 = 350 + 2 + 4 + 4 + MEDIA_COMMAND_LEN;
    assert_eq!(job_4230.pages[0][z_4230 + 3], 0x06); // 0x80 cleared
    opts_4230.peeler = true;
    assert!(encode_job(rj4230, &[&png_4230], &opts_4230).is_err());
    opts_4230.peeler = false;
    opts_4230.wait_tenths_sec = 2;
    assert!(encode_job(rj4230, &[&png_4230], &opts_4230).is_err());

    // RJ-2050 (661B inv, receipt-only continuous, NO ESC i !, n1 has 0x80 set, cancel = ESC @).
    let rj2050 = find_model("RJ-2050").unwrap();
    let png_2050 = make_png(120, 432, |x, y| if x == 0 && y == 0 { 0 } else { 255 });
    let mut opts_2050 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(426));
    opts_2050.margin_dots = 24;
    let job_2050 = encode_job(rj2050, &[&png_2050], &opts_2050).unwrap();
    assert!(job_2050.pages[0][..661].iter().all(|&b| b == 0));
    assert!(find_subslice(&job_2050.pages[0], &[0x1B, 0x69, 0x21]).is_none());
    let z_2050 = 661 + 2 + 4 + MEDIA_COMMAND_LEN;
    assert_eq!(job_2050.pages[0][z_2050 + 3], 0x86);
    assert_eq!(job_2050.job_trailer, vec![0x1B, 0x69, 0x61, 0xFF]);
    assert_eq!(cancel_command(rj2050), &[0x1B, 0x40]);

    // RJ-2050 rejects die-cut, auto_cut, and explicit auto_status.
    assert!(find_paper(rj2050, 422).is_none());
    let mut bad_2050 = TdRjPrintOptions::with_media(MediaInfoInput::OmitUnchanged {
        sensor_mode: MediaSensorMode::DieCut,
        width_mm: 51,
        length_mm: 26,
        printable_pins: 382,
        pin_offset_right: 25,
    });
    assert!(encode_job(rj2050, &[&png_2050], &bad_2050).is_err());
    bad_2050.media = MediaInfoInput::StandardPaperId(426);
    bad_2050.margin_dots = 24;
    bad_2050.auto_cut = true;
    assert!(encode_job(rj2050, &[&png_2050], &bad_2050).is_err());
    bad_2050.auto_cut = false;
    bad_2050.auto_status = Some(AutoStatusMode::Notify);
    assert!(encode_job(rj2050, &[&png_2050], &bad_2050).is_err());

    // RJ-3235B supports wait but NOT peeler; RJ-4255WB supports both peeler and wait + 661B inv.
    let rj3235 = find_model("RJ-3235B").unwrap();
    let mut o_3235 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    o_3235.wait_tenths_sec = 3;
    assert!(encode_job(rj3235, &[&png_3250], &o_3235).is_ok());
    o_3235.peeler = true;
    assert!(encode_job(rj3235, &[&png_3250], &o_3235).is_err());

    let rj4255 = find_model("RJ-4255WB").unwrap();
    let png_4255 = make_png(200, 788, |_, _| 255);
    let mut o_4255 = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(420));
    o_4255.peeler = true;
    o_4255.wait_tenths_sec = 8;
    let j_4255 = encode_job(rj4255, &[&png_4255], &o_4255).unwrap();
    assert!(j_4255.pages[0][..661].iter().all(|&b| b == 0));
    assert!(codec_rj::plan_job(find_model("TD-4420DN").unwrap(), &[], &[], &o_4255).is_err());
}

#[test]
fn software_mirror_flips_columns_and_respects_pin_offset_right() {
    let td2120 = find_model("TD-2120N").unwrap();
    // 51x26mm: pin_offset_right = 33, printable_pins = 382, line_bytes = 56.
    // Single black pixel at (x = 0, y = 0) -> pin 33 -> byte 4, bit (7 - 1) = 0x40.
    let png = make_png(100, 382, |x, y| if x == 0 && y == 0 { 0 } else { 255 });
    let mut opts = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(422));
    opts.compression = CompressionMode::Uncompressed;
    let normal = encode_job(td2120, &[&png], &opts).unwrap();
    opts.mirror = true;
    let mirrored = encode_job(td2120, &[&png], &opts).unwrap();

    let header_len = 200 + 2 + 4 + MEDIA_COMMAND_LEN + 13 + 4 + 5 + 2;
    let stride = 3 + 56;
    let line0_normal = &normal.pages[0][header_len + 3..header_len + stride];
    let line99_normal = &normal.pages[0][header_len + 99 * stride + 3..header_len + 100 * stride];
    assert_eq!(line0_normal[4], 0x40);
    assert!(line99_normal.iter().all(|&b| b == 0));

    let line0_mirror = &mirrored.pages[0][header_len + 3..header_len + stride];
    let line99_mirror = &mirrored.pages[0][header_len + 99 * stride + 3..header_len + 100 * stride];
    assert!(line0_mirror.iter().all(|&b| b == 0));
    assert_eq!(line99_mirror[4], 0x40);
}

#[test]
fn td4000_and_rj4000_legacy_encoders_follow_official_framing() {
    // TD-4100N: 350B inv, 127B right-aligned block (head_divide=0x0A, mnc=210, byte121=0),
    // ESC i M / A / K, no ESC i !, no ESC i a FF.
    let td4100 = find_model("TD-4100N").unwrap();
    let png = make_png(232, 864, |x, y| if x == 0 && y == 0 { 0 } else { 255 });
    let mut opts = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(421));
    opts.auto_cut = true;
    opts.cut_every = 2;
    let plan = plan_job(td4100, &[(232, 864, png.len())], &[0], &opts).unwrap();
    let job = encode_job(td4100, &[&png], &opts).unwrap();
    assert!(!plan.emits_mode_restore_trailer);
    assert!(job.job_trailer.is_empty());
    assert!(job.encoded_bytes <= plan.max_encoded_bytes);
    let p0 = &job.pages[0];
    assert!(p0[..350].iter().all(|&b| b == 0));
    assert_eq!(&p0[350..356], &[0x1B, 0x40, 0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(&p0[356..361], &MEDIA_COMMAND_PREFIX);
    assert_eq!(p0[361 + 12], 0x0A); // head_divide
    assert_eq!(&p0[361 + 113..361 + 115], &210_u16.to_le_bytes()); // mark_no_check_value
    assert_eq!(p0[361 + 121], 0x00); // wire_sensor_mode_zero
    let z = 356 + MEDIA_COMMAND_LEN;
    assert_eq!(&p0[z..z + 4], &[0x1B, 0x69, 0x7A, 0x8E]);
    assert_eq!(&p0[z + 13..z + 17], &[0x1B, 0x69, 0x4D, 0x40]);
    assert_eq!(&p0[z + 17..z + 21], &[0x1B, 0x69, 0x41, 0x02]);
    assert_eq!(&p0[z + 21..z + 25], &[0x1B, 0x69, 0x4B, 0x08]);
    assert!(find_subslice(p0, &[0x1B, 0x69, 0x21]).is_none());

    // RJ-4040: 350B inv, omits ESC i M and ESC i a FF, rejects rotate_180.
    let rj4040 = find_model("RJ-4040").unwrap();
    let png_rj = make_png(156, 788, |_, _| 255);
    let opts_rj = TdRjPrintOptions::with_media(MediaInfoInput::StandardPaperId(423));
    let job_rj = encode_job(rj4040, &[&png_rj], &opts_rj).unwrap();
    assert!(job_rj.job_trailer.is_empty());
    let z_rj = 350 + 2 + 4 + MEDIA_COMMAND_LEN;
    assert_eq!(&job_rj.pages[0][z_rj..z_rj + 4], &[0x1B, 0x69, 0x7A, 0x8E]);
    // Immediately followed by ESC i d (no ESC i M on RJ-4000).
    assert_eq!(&job_rj.pages[0][z_rj + 13..z_rj + 16], &[0x1B, 0x69, 0x64]);
    let mut bad_rot = opts_rj;
    bad_rot.rotate_180 = true;
    assert!(encode_job(rj4040, &[&png_rj], &bad_rot).is_err());

    // RJ-3050: receipt-only (continuous + black_mark), rejects die-cut.
    let rj3050 = find_model("RJ-3050").unwrap();
    assert!(!rj3050.capabilities.supports_die_cut);
    assert!(rj3050.capabilities.supports_black_mark);
}

#[test]
fn tdrj_fixed_length_over_255mm_uses_16bit_media_block_and_official_esc_i_z() {
    use super::media::{MediaBlockParams, build_media_block, encode_media_block};

    let wristband = |length_mm: f64| MediaBlockParams {
        sensor_mode: MediaSensorMode::BlackMark,
        width_mm: 25.4,
        length_mm,
        top_margin_mm: 3.0,
        bottom_margin_mm: 3.0,
        left_margin_mm: 1.5,
        right_margin_mm: 1.5,
        gap_mm: 0.0,
        mark_offset_mm: 0.0,
        mark_height_mm: 3.0,
    };

    // 1. TD-4550DNWB (td-g-modern 300 dpi): 25.4x279 mm black-mark wristband.
    let td4550 = find_model("TD-4550DNWB").unwrap();
    let blk4550 = build_media_block(td4550, &wristband(279.0)).unwrap();
    assert_eq!(blk4550.length_mm, 279);
    let lines4550 = u32::from(blk4550.image_area_length_dots);
    let png4550 = make_png(
        lines4550,
        u32::from(blk4550.image_area_width_dots),
        |_, _| 255,
    );
    let job4550 = encode_job(
        td4550,
        &[&png4550],
        &TdRjPrintOptions::with_media(MediaInfoInput::Custom(wristband(279.0))),
    )
    .unwrap();
    assert_eq!(job4550.media_length_mm, 279);
    let p0 = &job4550.pages[0];
    let mpos = find_subslice(p0, &MEDIA_COMMAND_PREFIX).unwrap();
    assert_eq!(&p0[mpos + 5 + 3..mpos + 5 + 5], &279_u16.to_le_bytes());
    let zpos = mpos + MEDIA_COMMAND_LEN;
    assert_eq!(
        &p0[zpos..zpos + 7],
        &[0x1B, 0x69, 0x7A, 0x86, 0x0B, 25, 279_u16 as u8]
    );
    assert_eq!(&p0[zpos + 7..zpos + 11], &lines4550.to_le_bytes());

    // 2. TD-2120N (td-g-2000 203 dpi, quality_priority=true): keeps 0xC6 (0x08 cleared).
    let td2120 = find_model("TD-2120N").unwrap();
    let blk2120 = build_media_block(td2120, &wristband(279.0)).unwrap();
    let png2120 = make_png(
        u32::from(blk2120.image_area_length_dots),
        u32::from(blk2120.image_area_width_dots),
        |_, _| 255,
    );
    let mut opts2120 = TdRjPrintOptions::with_media(MediaInfoInput::Custom(wristband(279.0)));
    opts2120.quality_priority = true;
    let job2120 = encode_job(td2120, &[&png2120], &opts2120).unwrap();
    let z2120 =
        find_subslice(&job2120.pages[0], &MEDIA_COMMAND_PREFIX).unwrap() + MEDIA_COMMAND_LEN;
    assert_eq!(
        &job2120.pages[0][z2120..z2120 + 7],
        &[0x1B, 0x69, 0x7A, 0xC6, 0x0B, 25, 279_u16 as u8]
    );

    // 3. RJ-4250WB (rj-g 203 dpi): bit 7 (0x80) stays 0 AND bit 3 (0x08) cleared -> n1 = 0x06.
    let rj4250 = find_model("RJ-4250WB").unwrap();
    let blk4250 = build_media_block(rj4250, &wristband(279.0)).unwrap();
    let png4250 = make_png(
        u32::from(blk4250.image_area_length_dots),
        u32::from(blk4250.image_area_width_dots),
        |_, _| 255,
    );
    let job4250 = encode_job(
        rj4250,
        &[&png4250],
        &TdRjPrintOptions::with_media(MediaInfoInput::Custom(wristband(279.0))),
    )
    .unwrap();
    let z4250 =
        find_subslice(&job4250.pages[0], &MEDIA_COMMAND_PREFIX).unwrap() + MEDIA_COMMAND_LEN;
    assert_eq!(
        &job4250.pages[0][z4250..z4250 + 7],
        &[0x1B, 0x69, 0x7A, 0x06, 0x0B, 25, 279_u16 as u8]
    );

    // 4. Raw127 with 292 mm wristband succeeds and preserves exact 16-bit block length.
    let blk292 = build_media_block(td4550, &wristband(292.0)).unwrap();
    let raw292 = encode_media_block(&blk292).unwrap();
    let png292 = make_png(
        u32::from(blk292.image_area_length_dots),
        u32::from(blk292.image_area_width_dots),
        |_, _| 255,
    );
    let job292 = encode_job(
        td4550,
        &[&png292],
        &TdRjPrintOptions::with_media(MediaInfoInput::Raw127(raw292)),
    )
    .unwrap();
    assert_eq!(job292.media_length_mm, 292);
    let z292 = find_subslice(&job292.pages[0], &MEDIA_COMMAND_PREFIX).unwrap() + MEDIA_COMMAND_LEN;
    assert_eq!(
        &job292.pages[0][z292..z292 + 7],
        &[0x1B, 0x69, 0x7A, 0x86, 0x0B, 25, 292_u16 as u8]
    );

    // 5. OmitUnchanged with 16-bit length_mm=279 also clears PI_LENGTH (0x08).
    let job_omit = encode_job(
        td4550,
        &[&png4550],
        &TdRjPrintOptions::with_media(MediaInfoInput::OmitUnchanged {
            sensor_mode: MediaSensorMode::BlackMark,
            width_mm: 25,
            length_mm: 279,
            printable_pins: blk4550.image_area_width_dots,
            pin_offset_right: td4550.head_pins
                - blk4550.pin_offset_left
                - blk4550.image_area_width_dots,
        }),
    )
    .unwrap();
    assert_eq!(job_omit.media_length_mm, 279);
    let z_omit = find_subslice(&job_omit.pages[0], &[0x1B, 0x69, 0x7A]).unwrap();
    assert_eq!(
        &job_omit.pages[0][z_omit..z_omit + 7],
        &[0x1B, 0x69, 0x7A, 0x86, 0x0B, 25, 279_u16 as u8]
    );

    // 6. Boundary: 255 mm keeps PI_LENGTH (0x08) set -> n1 = 0x8E, n4 = 0xFF.
    let blk255 = build_media_block(td4550, &wristband(255.0)).unwrap();
    let png255 = make_png(
        u32::from(blk255.image_area_length_dots),
        u32::from(blk255.image_area_width_dots),
        |_, _| 255,
    );
    let job255 = encode_job(
        td4550,
        &[&png255],
        &TdRjPrintOptions::with_media(MediaInfoInput::Custom(wristband(255.0))),
    )
    .unwrap();
    let z255 = find_subslice(&job255.pages[0], &MEDIA_COMMAND_PREFIX).unwrap() + MEDIA_COMMAND_LEN;
    assert_eq!(
        &job255.pages[0][z255..z255 + 7],
        &[0x1B, 0x69, 0x7A, 0x8E, 0x0B, 25, 0xFF]
    );

    // 7. Every model that supports synthesis + fixed media builds a valid block at its max length.
    for model in all_models() {
        let mode = if model.capabilities.supports_black_mark {
            MediaSensorMode::BlackMark
        } else if model.capabilities.supports_die_cut {
            MediaSensorMode::DieCut
        } else {
            continue;
        };
        if super::media::default_energy_rank(model, mode).is_none() {
            continue;
        }
        let max_mm = (f64::from(model.limits.max_raster_lines) * 25.4
            / f64::from(model.resolution_dpi))
        .round()
        .min(3000.0);
        let max_blk = build_media_block(
            model,
            &MediaBlockParams {
                sensor_mode: mode,
                width_mm: 25.4,
                length_mm: max_mm,
                top_margin_mm: 3.0,
                bottom_margin_mm: 3.0,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: if mode == MediaSensorMode::DieCut {
                    3.0
                } else {
                    0.0
                },
                mark_offset_mm: 0.0,
                mark_height_mm: if mode == MediaSensorMode::BlackMark {
                    3.0
                } else {
                    0.0
                },
            },
        )
        .unwrap_or_else(|e| panic!("{} max length {max_mm} mm failed: {e}", model.short_name));
        assert!(
            u32::from(max_blk.image_area_length_dots) <= model.limits.max_raster_lines,
            "{} image lines {} > {}",
            model.short_name,
            max_blk.image_area_length_dots,
            model.limits.max_raster_lines
        );
    }
}
