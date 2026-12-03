//! Independent byte-exact unit tests for Brother QL2 (`ql2-bson`) Mode 9 compression, TIFF
//! PackBits compression, job planning, and job encoding across all 6 models and both print heads.
//!
//! All wire expectations are derived independently from confirmed official application command
//! specifications rather than copied from encoder output.
use super::{
    encoding::{
        CUSTOM_RECORD_MAX_BYTES, DENSITY_PRINTER_DEFAULT, Ql2Compression, Ql2PrintOptions,
        Ql2Resolution, build_print_info, cancel_command, encode_density_byte, encode_job, plan_job,
    },
    media::find_media,
    mode9::{
        MODE9_BLANK_LINE, MODE9_IDENTICAL_LINE, decode_mode9_stream, encode_mode9_line,
        encode_mode9_lines, mode9_fallback_line_len, mode9_page_max_bytes, packbits_encode,
        packbits_max_len,
    },
    models::{QL_2010, QL_2110, QL_2140NW, QL_2150NWB, QL_4110, QL_4150NWB, QL2_INVALIDATE_BYTES},
};
use image::{ImageBuffer, ImageFormat, Luma, Rgba};
use std::io::Cursor;

pub(super) fn make_rgba_png(width: u32, height: u32, pixels: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
    let mut img = ImageBuffer::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for &(x, y, rgba) in pixels {
        img.put_pixel(x, y, Rgba(rgba));
    }
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).unwrap();
    buf.into_inner()
}

fn make_luma_png(width: u32, height: u32, black_pixels: &[(u32, u32)]) -> Vec<u8> {
    let mut img = ImageBuffer::from_pixel(width, height, Luma([255_u8]));
    for &(x, y) in black_pixels {
        img.put_pixel(x, y, Luma([0_u8]));
    }
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).unwrap();
    buf.into_inner()
}

#[test]
fn density_encoding_cancel_command_and_print_info_match_wire_spec() {
    assert_eq!(encode_density_byte(None), Some(DENSITY_PRINTER_DEFAULT));
    assert_eq!(encode_density_byte(Some(-5)), Some(0x7B));
    assert_eq!(encode_density_byte(Some(-1)), Some(0x7F));
    assert_eq!(encode_density_byte(Some(0)), Some(0x80));
    assert_eq!(encode_density_byte(Some(1)), Some(0x81));
    assert_eq!(encode_density_byte(Some(5)), Some(0x85));
    assert_eq!(encode_density_byte(Some(-6)), None);
    assert_eq!(encode_density_byte(Some(6)), None);

    let cancel = cancel_command();
    assert_eq!(cancel.len(), QL2_INVALIDATE_BYTES + 3);
    assert!(cancel[..661].iter().all(|&b| b == 0x00));
    assert_eq!(&cancel[661..], &[0x1B, 0x69, 0x18]);

    // Self-expiring 47x71 mm sets n10 = 0x01 (energy_up) and PI_LENGTH bit 0x08.
    let exp = find_media(&QL_2110, "47x71selfexpiring").unwrap();
    assert_eq!(
        build_print_info(exp, 769, true, false),
        [
            0x1B, 0x69, 0x7A, 0x8E, 0x0B, 47, 71, 0x01, 0x03, 0x00, 0x00, 0x00, 0x01
        ]
    );
    // Continuous 62 mm with quality_priority on page 2 -> n1 = 0xC6, n9 = 0x01, n10 = 0x00.
    let cont62 = find_media(&QL_2110, "62").unwrap();
    assert_eq!(
        build_print_info(cont62, 300, false, true),
        [
            0x1B, 0x69, 0x7A, 0xC6, 0x0A, 62, 0, 0x2C, 0x01, 0x00, 0x00, 0x01, 0x00
        ]
    );
}

#[test]
fn tiff_packbits_handles_runs_literals_and_160_byte_two_chunk_fallback() {
    assert_eq!(packbits_max_len(90), 91);
    assert_eq!(packbits_max_len(160), 162);

    // 90 bytes of 0xAA -> single repeat run [-(90-1) = 0xA7, 0xAA]
    let all_aa = [0xAA_u8; 90];
    assert_eq!(packbits_encode(&all_aa), vec![0xA7, 0xAA]);

    // Incompressible 90-byte ramp -> literal fallback: [89, 0..90] (91 bytes).
    let ramp90: Vec<u8> = (0..90).map(|i| i as u8).collect();
    let packed90 = packbits_encode(&ramp90);
    assert_eq!(packed90.len(), 91);
    assert_eq!(packed90[0], 89);
    assert_eq!(&packed90[1..], ramp90.as_slice());

    // Incompressible 160-byte 1280-pin line -> 2 literal chunks: 128B (0x7F) + 32B (0x1F) = 162B.
    let ramp160: Vec<u8> = (0..160).map(|i| i as u8).collect();
    let packed160 = packbits_encode(&ramp160);
    assert_eq!(packed160.len(), 162);
    assert_eq!(packed160[0], 0x7F);
    assert_eq!(&packed160[1..129], &ramp160[..128]);
    assert_eq!(packed160[129], 31);
    assert_eq!(&packed160[130..], &ramp160[128..]);
}

#[test]
fn mode9_line_encoding_matches_exact_delta_replace_repeat_fallback_and_chunking() {
    // 1. Blank line (all-zero) -> 1 byte 0xFF
    let zero90 = [0_u8; 90];
    assert_eq!(encode_mode9_line(&zero90, None, 94), vec![MODE9_BLANK_LINE]);
    assert_eq!(
        encode_mode9_line(&zero90, Some(&zero90), 94),
        vec![MODE9_BLANK_LINE]
    );

    // 2. Identical non-zero line -> 1 byte 0x00 on line >= 1
    let mut line_a = [0_u8; 90];
    line_a[20] = 0x80;
    assert_eq!(
        encode_mode9_line(&line_a, Some(&line_a), 94),
        vec![MODE9_IDENTICAL_LINE]
    );

    // 3. Single changed byte at offset 20 (>= 15 -> 0x78, ext 20-15 = 5, len 1 -> 0x78 | 0 = 0x78):
    // cmd_count=1, [0x78, 0x05, 0x80]
    let mut line_b = line_a;
    line_b[20] = 0xC0;
    assert_eq!(
        encode_mode9_line(&line_b, Some(&line_a), 94),
        vec![0x01, 0x78, 0x05, 0xC0]
    );

    // 4. Repeat run of 40 bytes of 0xFF at offset 5 (>= 3 -> 0xE0, ext 2; count 40 >= 33 -> 0x1F, ext 7):
    // cmd_count=1, [0xFF, 0x02, 0x07, 0xFF]
    let mut prev_rep = [0_u8; 90];
    prev_rep[0] = 0x01; // non-zero so line is not blank
    let mut cur_rep = prev_rep;
    cur_rep[5..45].fill(0xFF);
    assert_eq!(
        encode_mode9_line(&cur_rep, Some(&prev_rep), 94),
        vec![0x01, 0xFF, 0x02, 0x07, 0xFF]
    );

    // 5. Fallback on incompressible 90B & 160B lines (cmd output >= 94 -> [0x01, 0x07, len-8, raw...])
    let ramp90: Vec<u8> = (0..90).map(|i| (i as u8) ^ 0x5A).collect();
    let enc90 = encode_mode9_line(&ramp90, None, 94);
    assert_eq!(enc90.len(), mode9_fallback_line_len(90));
    assert_eq!(&enc90[..3], &[0x01, 0x07, 82]);
    assert_eq!(&enc90[3..], ramp90.as_slice());

    let ramp160: Vec<u8> = (0..160).map(|i| ((i * 7) as u8) ^ 0xA5).collect();
    let enc160 = encode_mode9_line(&ramp160, None, 94);
    assert_eq!(enc160.len(), mode9_fallback_line_len(160));
    assert_eq!(&enc160[..3], &[0x01, 0x07, 152]);
    assert_eq!(&enc160[3..], ramp160.as_slice());

    // 6. Chunking across 661-byte boundary (10 fallback 90B lines = 930B -> 7*93=651B chunk + 3*93=279B chunk)
    let lines10: Vec<Vec<u8>> = (0..10)
        .map(|row| (0..90).map(|i| ((i + row * 13) as u8) ^ 0x55).collect())
        .collect();
    let stream = encode_mode9_lines(&lines10, 94, 661);
    assert!(stream.len() <= mode9_page_max_bytes(10, 90, 94, 661).unwrap());
    // First chunk header: 1B 5E 39 <651 LE = 0x8B, 0x02>
    assert_eq!(&stream[0..5], &[0x1B, 0x5E, 0x39, 0x8B, 0x02]);
    // Second chunk starts at 5 + 651 = 656: 1B 5E 39 <279 LE = 0x17, 0x01>
    assert_eq!(&stream[656..661], &[0x1B, 0x5E, 0x39, 0x17, 0x01]);
    assert_eq!(stream.len(), 5 + 651 + 5 + 279);
    // Round-trip decode verifies 100% bit-exact recovery!
    assert_eq!(decode_mode9_stream(&stream, 90).unwrap(), lines10);
}

#[test]
fn mode9_round_trips_complex_mixed_patterns_losslessly() {
    // Exercise tricky delta/repeat transitions: repeat starting inside matching prev bytes,
    // repeat ending inside matching prev bytes, 2-byte repeat after literal diff, trailing repeat,
    // long ext255 offsets on 160-byte lines, and blank/identical interleaving.
    let mut lines: Vec<Vec<u8>> = Vec::new();
    let mut l0 = vec![0_u8; 160];
    l0[0] = 0xAA;
    l0[1] = 0xBB;
    l0[2] = 0xAA;
    l0[150..155].fill(0xCC);
    lines.push(l0);

    let mut l1 = vec![0_u8; 160];
    l1[0] = 0xAA;
    l1[1] = 0xAA;
    l1[2] = 0xAA;
    l1[10] = 0x11;
    l1[11] = 0x22;
    l1[12] = 0x22; // 2-byte repeat after diff
    l1[13] = 0x33;
    l1[14] = 0x44;
    l1[15] = 0x44;
    l1[16] = 0x44; // 3-byte repeat after diff -> replace + repeat
    l1[150..155].fill(0xCC);
    lines.push(l1);

    // Line identical to l1
    lines.push(lines[1].clone());
    // All-zero line
    lines.push(vec![0_u8; 160]);
    // Line with single change at byte 159 (large offset) and trailing 3-byte repeat
    let mut l4 = vec![0_u8; 160];
    l4[157..160].fill(0x77);
    lines.push(l4);
    // Line matching prefix of l4 then 2-byte repeat at end
    let mut l5 = vec![0_u8; 160];
    l5[157] = 0x77;
    l5[158] = 0x88;
    l5[159] = 0x88;
    lines.push(l5);
    // Line matching l5[158] then changing l5[159] to 0x88 again
    let mut l6 = vec![0_u8; 160];
    l6[156] = 0x12;
    l6[157] = 0x77;
    l6[158] = 0x88;
    l6[159] = 0x88;
    lines.push(l6);

    let stream = encode_mode9_lines(&lines, 94, 661);
    let decoded = decode_mode9_stream(&stream, 160).unwrap();
    assert_eq!(decoded, lines);
}

#[test]
fn continuous_720pin_tiff_job_matches_exact_official_wire_sequence() {
    // 62 mm continuous on QL-2140NW: printable_pins = 697, left_margin = 12, right_margin = 11.
    // Width = 80 dots + 2 * 35 margin = 150 dots (exact minimum total length at 300 dpi).
    let media = find_media(&QL_2140NW, "62").unwrap();
    // Put a single black pixel at (x=0, y=0) -> pin = right_margin(11) + 0 = 11 -> byte 1, bit 0x10!
    // Put a single black pixel at (x=79, y=696) -> pin = 11 + 696 = 707 -> byte 88, bit 0x10!
    let png = make_luma_png(80, 697, &[(0, 0), (79, 696)]);
    let opts = Ql2PrintOptions {
        density: Some(2), // +2 ^ 0x80 = 0x82
        custom_record: Some("BATCH-01".to_owned()),
        ..Ql2PrintOptions::default_for(&QL_2140NW)
    };
    let plan = plan_job(&QL_2140NW, &[(80, 697, png.len())], &[0], media, &opts).unwrap();
    assert_eq!(plan.page_count, 1);
    assert_eq!(plan.margin_dots, 35);
    assert_eq!(plan.raster_height_pins, 697);
    assert_eq!(plan.raster_length_limits, (80, 11_741));
    assert_eq!(plan.cut_after, vec![true]);

    let job = encode_job(&QL_2140NW, &[&png], media, &opts).unwrap();
    assert_eq!(job.pages.len(), 1);
    assert!(job.encoded_bytes <= plan.encoded_bytes);

    let mut expected = vec![0x00_u8; 661];
    expected.extend_from_slice(&[
        0x1B, 0x40, // ESC @
        0x1B, 0x69, 0x61, 0x01, // ESC i a 01
        0x1B, 0x69, 0x21, 0x00, // ESC i ! 00 (Notify)
        0x1B, 0x69, 0x70, 0x01, // ESC i p 01 (Stored-up print)
        0x1B, 0x69, 0x7A, 0x86, 0x0A, 62, 0, 80, 0, 0, 0, 0x00, 0x00, // ESC i z
        0x1B, 0x69, 0x4B, 0x08, // ESC i K (cut_at_end)
        0x1B, 0x69, 0x4D, 0x40, // ESC i M (auto_cut)
        0x1B, 0x69, 0x41, 0x01, // ESC i A 01
        0x1B, 0x69, 0x55, 0x68, 0x00, 0x82, // ESC i U h 00 82 (+2)
        0x1B, 0x69, 0x64, 35, 0, // ESC i d 35 0
        0x4D, 0x02, // M 02 (TIFF)
        0x1B, 0x69, 0x11, 0x53, 0x64, 0x01, 0x08, 0x00, // ESC i DC1 S d 01 len=8
        b'B', b'A', b'T', b'C', b'H', b'-', b'0', b'1', // custom record
        0x1B, 0x69, 0x4C, 0x00, 0x01, 0x01, // ESC i L mono
        0x1B, 0x69, 0x43, 0x01, 0xFF, 0xFF, 0xFF, // ESC i C mono
    ]);
    // Line 0: 90B with only byte[1] = 0x10 -> PackBits: [0x01, 0x00, 0x10, -(88-1)=0xA9, 0x00] (5B)
    expected.extend_from_slice(&[0x67, 0x00, 0x05, 0x01, 0x00, 0x10, 0xA9, 0x00]);
    // Lines 1..=78: 78 blank lines -> 78 * 0x5A ('Z')
    expected.resize(expected.len() + 78, 0x5A);
    // Line 79: 90B with only byte[88] = 0x10 -> PackBits: [-(88-1)=0xA9, 0x00, 0x01, 0x10, 0x00] (5B)
    expected.extend_from_slice(&[0x67, 0x00, 0x05, 0xA9, 0x00, 0x01, 0x10, 0x00]);
    // Last page terminator (no ESC i a FF on QL2)
    expected.push(0x1A);

    assert_eq!(job.pages[0], expected);
}

#[test]
fn die_cut_multipage_and_ql2010_without_auto_cut_match_wire_spec() {
    // QL-2010: auto_cut unsupported (omits ESC i A, ESC i M = 0x00); 29x90 mm die-cut (993 x 307 px,
    // left_margin = 6, right_margin = 407, printable_pins = 307).
    let media = find_media(&QL_2010, "29x90").unwrap();
    let png = make_luma_png(993, 307, &[(0, 0)]); // pin = 407 + 0 = 407 -> byte 50, bit 0x01
    let opts = Ql2PrintOptions {
        copies: 2,
        ..Ql2PrintOptions::default_for(&QL_2010)
    };
    assert!(!opts.auto_cut);
    let mut job = encode_job(&QL_2010, &[&png], media, &opts).unwrap();
    assert_eq!(job.pages.len(), 2);
    assert_eq!(job.cut_after, vec![false, true]);

    // Page 0 header check: 661 zeros + ESC @ + ESC i a 01 + ESC i ! 00 + ESC i p 01 + ESC i z (n9=0)
    let p0 = &job.pages[0];
    assert!(p0[..661].iter().all(|&b| b == 0));
    assert_eq!(&p0[661..667], &[0x1B, 0x40, 0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(&p0[667..671], &[0x1B, 0x69, 0x21, 0x00]);
    assert_eq!(&p0[671..675], &[0x1B, 0x69, 0x70, 0x01]);
    // ESC i z: die-cut 29x90, 993 = 0x03E1, first page n9=0, n10=0
    assert_eq!(
        &p0[675..688],
        &[
            0x1B, 0x69, 0x7A, 0x8E, 0x0B, 29, 90, 0xE1, 0x03, 0x00, 0x00, 0x00, 0x00
        ]
    );
    // ESC i K 08 + ESC i M 00 + NO ESC i A + ESC i U h 00 FF + ESC i d 00 00 + M 02
    assert_eq!(
        &p0[688..709],
        &[
            0x1B, 0x69, 0x4B, 0x08, // ESC i K
            0x1B, 0x69, 0x4D, 0x00, // ESC i M (no auto cut)
            0x1B, 0x69, 0x55, 0x68, 0x00, 0xFF, // ESC i U h default
            0x1B, 0x69, 0x64, 0x00, 0x00, // ESC i d 0 (die-cut)
            0x4D, 0x02, // M 02
        ]
    );
    assert_eq!(*p0.last().unwrap(), 0x0C);

    // Page 1 has no invalidate/ESC @, sets ESC i z n9 = 0x01, and ends with 0x1A.
    let p1 = &job.pages[1];
    assert_eq!(&p1[0..4], &[0x1B, 0x69, 0x61, 0x01]);
    assert_eq!(p1[12 + 11], 0x01);
    assert_eq!(*p1.last().unwrap(), 0x1A);

    // Toggling auto_status_notify patches ESC i ! on every page in-place.
    job.set_auto_status_notify(&QL_2010, false);
    assert_eq!(&job.pages[0][667..671], &[0x1B, 0x69, 0x21, 0x01]);
    assert_eq!(&job.pages[1][4..8], &[0x1B, 0x69, 0x21, 0x01]);
}

#[test]
fn bicolor_62mm_emits_bicolor_color_info_and_paired_g_frames_without_z() {
    let media = find_media(&QL_2150NWB, "62").unwrap();
    // Line 0: black pixel at y=0 (pin 11 -> byte 1 bit 0x10), red pixel at y=8 (pin 19 -> byte 2 bit 0x10).
    // Lines 1..=79: completely white -> MUST still emit paired `g` black + `g` red (no `Z`!).
    let png = make_rgba_png(
        80,
        697,
        &[(0, 0, [0, 0, 0, 255]), (0, 8, [230, 10, 10, 255])],
    );
    let opts = Ql2PrintOptions {
        two_color: true,
        auto_cut: true,
        cut_every: 2,
        ..Ql2PrintOptions::default_for(&QL_2150NWB)
    };
    let job = encode_job(&QL_2150NWB, &[&png], media, &opts).unwrap();
    let p0 = &job.pages[0];

    // Header up to color info (661 + 2 + 4 + 4 + 4 + 13 + 4 + 4 + 4 + 6 + 5 + 2 = 713)
    assert_eq!(&p0[688..692], &[0x1B, 0x69, 0x4B, 0x09]); // two_color (0x01) | cut_at_end (0x08)
    assert_eq!(
        &p0[692..700],
        &[0x1B, 0x69, 0x4D, 0x40, 0x1B, 0x69, 0x41, 0x02]
    );
    assert_eq!(&p0[711..713], &[0x4D, 0x02]); // TIFF only
    // BiColor line control + color info (16 bytes)
    assert_eq!(
        &p0[713..729],
        &[
            0x1B, 0x69, 0x4C, 0x01, 0x02, 0x01, // ESC i L bi-color
            0x1B, 0x69, 0x43, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, // ESC i C black+red
        ]
    );

    let raster = &p0[729..p0.len() - 1];
    // Line 0 black: byte[1] = 0x10 -> g 00 05 01 00 10 A9 00 (8B)
    // Line 0 red: byte[2] = 0x10 -> g 00 06 FF 00 00 10 AA 00 (9B)
    let black0 = [0x67, 0x00, 0x05, 0x01, 0x00, 0x10, 0xA9, 0x00];
    let red0 = [0x67, 0x00, 0x06, 0xFF, 0x00, 0x00, 0x10, 0xAA, 0x00];
    assert_eq!(&raster[..8], &black0);
    assert_eq!(&raster[8..17], &red0);

    // Every blank line 1..=79 emits TWO identical 5B `g 00 02 A7 00` frames (90 zeros = 0xA7 0x00), never `Z` or `w`!
    let blank_g = [0x67, 0x00, 0x02, 0xA7, 0x00];
    let rest = &raster[17..];
    assert_eq!(rest.len(), 79 * 2 * blank_g.len());
    for chunk in rest.chunks_exact(blank_g.len()) {
        assert_eq!(chunk, &blank_g);
    }
    assert_eq!(*p0.last().unwrap(), 0x1A);
}

#[test]
fn wide_1280pin_mode9_and_600dpi_encode_accurately() {
    // 1. QL-4150NWB (1280-pin, 160B/line) on 103.6 mm continuous (wire_width=104, printable=1200,
    //    left_margin=24, right_margin=56) using Mode 9 (M 06, NO 1B 5E 40!).
    let media104 = find_media(&QL_4150NWB, "103.6").unwrap();
    // Min total length at 300 dpi = 300 dots; default margin = 35 -> min raster lines = 230.
    let png104 = make_luma_png(230, 1200, &[(0, 0), (1, 0), (229, 1199)]);
    let opts_m9 = Ql2PrintOptions {
        compression: Ql2Compression::Mode9,
        ..Ql2PrintOptions::default_for(&QL_4150NWB)
    };
    let job = encode_job(&QL_4150NWB, &[&png104], media104, &opts_m9).unwrap();
    let p0 = &job.pages[0];
    // Confirm M 06 is emitted and legacy 1B 5E 40 is NEVER emitted.
    assert!(!p0.windows(3).any(|w| w == [0x1B, 0x5E, 0x40]));
    // ESC i z has wire_width_mm = 104, raster_lines = 230.
    assert_eq!(p0[675 + 5], 104);
    assert_eq!(
        u32::from_le_bytes([p0[682], p0[683], p0[684], p0[685]]),
        230
    );
    // Compression byte at offset 711..713 is M 06, followed by 13B mono color info, then 1B 5E 39.
    assert_eq!(&p0[711..713], &[0x4D, 0x06]);
    let m9_stream = &p0[726..p0.len() - 1];
    assert_eq!(&m9_stream[..3], &[0x1B, 0x5E, 0x39]);
    let decoded = decode_mode9_stream(m9_stream, 160).unwrap();
    assert_eq!(decoded.len(), 230);
    // Pixel (0, 0) -> pin = right_margin(56) + 0 = 56 -> byte 7, bit 0x80
    assert_eq!(decoded[0][7], 0x80);
    // Line 1 identical to line 0
    assert_eq!(decoded[1], decoded[0]);
    // Lines 2..229 blank
    assert!(decoded[2..229].iter().all(|l| l.iter().all(|&b| b == 0)));
    // Pixel (229, 1199) -> pin = 56 + 1199 = 1255 -> byte 156, bit 0x01
    assert_eq!(decoded[229][156], 0x01);

    // 2. QL-2110 300x600 high-resolution on 62 mm continuous: margin defaults to 70, min lines = 160,
    //    ESC i K sets bit 6 (0x40).
    let media62 = find_media(&QL_2110, "62").unwrap();
    let png600 = make_luma_png(160, 697, &[(0, 0)]);
    let opts_hi = Ql2PrintOptions {
        resolution: Ql2Resolution::HighResolution,
        mirror: true,
        ..Ql2PrintOptions::default_for(&QL_2110)
    };
    let job_hi = encode_job(&QL_2110, &[&png600], media62, &opts_hi).unwrap();
    let h0 = &job_hi.pages[0];
    assert_eq!(&h0[688..692], &[0x1B, 0x69, 0x4B, 0x48]); // 0x40 high_res | 0x08 cut_at_end
    assert_eq!(&h0[706..711], &[0x1B, 0x69, 0x64, 70, 0]); // margin = 70 dots @ 600 dpi
    // Mirror moved pixel from x=0 to x=159, so first 159 lines are blank `Z` and last line has pixel.
    let raster = &h0[726..h0.len() - 1];
    assert!(raster[..159].iter().all(|&b| b == 0x5A));
    assert_eq!(
        &raster[159..],
        &[0x67, 0x00, 0x05, 0x01, 0x00, 0x10, 0xA9, 0x00]
    );
}

#[test]
fn capability_validation_rejects_unsupported_combinations() {
    let m62_2010 = find_media(&QL_2010, "62").unwrap();
    let m62_2110 = find_media(&QL_2110, "62").unwrap();
    let m29_2110 = find_media(&QL_2110, "29").unwrap();
    let m104_4110 = find_media(&QL_4110, "103.6").unwrap();

    // QL-2010 rejects auto_cut, high_resolution, two_color, and 54mm/round/4-inch media.
    assert!(
        Ql2PrintOptions::default()
            .validate(&QL_2010, m62_2010)
            .is_err()
    );
    assert!(
        Ql2PrintOptions {
            resolution: Ql2Resolution::HighResolution,
            ..Ql2PrintOptions::default_for(&QL_2010)
        }
        .validate(&QL_2010, m62_2010)
        .is_err()
    );
    assert!(
        Ql2PrintOptions {
            two_color: true,
            ..Ql2PrintOptions::default_for(&QL_2010)
        }
        .validate(&QL_2010, m62_2010)
        .is_err()
    );
    assert!(
        Ql2PrintOptions::default_for(&QL_2010)
            .validate(&QL_2010, m104_4110)
            .is_err()
    );

    // QL-4110 rejects high_resolution and two_color.
    let m62_4110 = find_media(&QL_4110, "62").unwrap();
    assert!(
        Ql2PrintOptions {
            resolution: Ql2Resolution::HighResolution,
            ..Ql2PrintOptions::default_for(&QL_4110)
        }
        .validate(&QL_4110, m62_4110)
        .is_err()
    );
    assert!(
        Ql2PrintOptions {
            two_color: true,
            ..Ql2PrintOptions::default_for(&QL_4110)
        }
        .validate(&QL_4110, m62_4110)
        .is_err()
    );

    // Bi-color on QL-2110 rejects non-62mm, 600dpi, quality_priority, and Mode 9.
    for bad in [
        Ql2PrintOptions {
            two_color: true,
            resolution: Ql2Resolution::HighResolution,
            ..Ql2PrintOptions::default_for(&QL_2110)
        },
        Ql2PrintOptions {
            two_color: true,
            quality_priority: true,
            ..Ql2PrintOptions::default_for(&QL_2110)
        },
        Ql2PrintOptions {
            two_color: true,
            compression: Ql2Compression::Mode9,
            ..Ql2PrintOptions::default_for(&QL_2110)
        },
    ] {
        assert!(bad.validate(&QL_2110, m62_2110).is_err());
    }
    assert!(
        Ql2PrintOptions {
            two_color: true,
            ..Ql2PrintOptions::default_for(&QL_2110)
        }
        .validate(&QL_2110, m29_2110)
        .is_err()
    );

    // Density out of range, custom record > 64 bytes, non-zero die-cut margin, short continuous PNG.
    assert!(
        Ql2PrintOptions {
            density: Some(6),
            ..Ql2PrintOptions::default_for(&QL_2110)
        }
        .validate(&QL_2110, m62_2110)
        .is_err()
    );
    assert!(
        Ql2PrintOptions {
            custom_record: Some("A".repeat(CUSTOM_RECORD_MAX_BYTES + 1)),
            ..Ql2PrintOptions::default_for(&QL_2110)
        }
        .validate(&QL_2110, m62_2110)
        .is_err()
    );
    let dc = find_media(&QL_2110, "29x90").unwrap();
    assert!(
        Ql2PrintOptions {
            margin_dots: Some(35),
            ..Ql2PrintOptions::default_for(&QL_2110)
        }
        .validate(&QL_2110, dc)
        .is_err()
    );
    assert!(
        plan_job(
            &QL_2110,
            &[(79, 697, 100)],
            &[0],
            m62_2110,
            &Ql2PrintOptions::default_for(&QL_2110)
        )
        .is_err()
    );
}
