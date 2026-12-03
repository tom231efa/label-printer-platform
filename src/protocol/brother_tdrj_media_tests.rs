//! Byte-for-byte tests for the Brother TD / RJ 127-byte media information block against all five
//! official Raster Command Reference samples, plus builder/parser round-trip and policy tests.
use super::{
    media::{
        FIXED_SENSOR_ID, MEDIA_BLOCK_LEN, MEDIA_COMMAND_LEN, MEDIA_COMMAND_PREFIX,
        MediaBlockParams, MediaInfoBlock, MediaInfoInput, MediaSensorMode, build_media_block,
        build_media_block_from_standard_paper, default_energy_rank, encode_media_block,
        encode_media_command, parse_media_block, parse_media_command, round_decimal_div,
    },
    models::find_model,
    papers::find_paper,
    raster::resolve_media,
};

fn build_official_sample(entries: &[(usize, &[u8])]) -> [u8; MEDIA_BLOCK_LEN] {
    let mut block = [0_u8; MEDIA_BLOCK_LEN];
    for &(offset, bytes) in entries {
        block[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    block
}

/// Official sample #1: Raster Command Reference TD-2000 v1.01 p.28 (51 x 26 mm, 203 dpi, 448 pins).
fn sample_td2000_51x26_203() -> [u8; MEDIA_BLOCK_LEN] {
    build_official_sample(&[
        (0, &[0x3F, 0x04, 0x33, 0x1A, 0x00, 0x37]),
        (6, &[0x21, 0x00, 0x7E, 0x01, 0x9D, 0x00]),
        (21, &[0xB4, 0x01]),
        (77, b"51mm x 26mm"),
        (93, b"2.0\" x 1.0\""),
        (111, &[0xE5, 0x00]),
        (115, &[0x18, 0x00]),
        (121, &[0x01, 0x18, 0x00]),
    ])
}

/// Official sample #2: Raster Command Reference TD-23xxD v1.00 p.31/36 (51 x 26 mm, 300 dpi, 696 pins).
fn sample_td2300d_51x26_300() -> [u8; MEDIA_BLOCK_LEN] {
    build_official_sample(&[
        (0, &[0x3F, 0x0A, 0x33, 0x1A, 0x00, 0x33]),
        (6, &[0x43, 0x00, 0x33, 0x02, 0xE6, 0x00]),
        (21, &[0xA6, 0x01]),
        (77, b"51mm x 26mm"),
        (93, b"2.0\" x 1.0\""),
        (111, &[0x51, 0x01]),
        (115, &[0x23, 0x00]),
        (121, &[0x01, 0x23, 0x00]),
    ])
}

/// Official sample #3: Raster Command Reference TD-4000D v1.03 p.34 (102 x 152 mm, 300 dpi, 1280 pins).
fn sample_td4000d_102x152_300() -> [u8; MEDIA_BLOCK_LEN] {
    build_official_sample(&[
        (0, &[0x3F, 0x0A, 0x66, 0x98, 0x00, 0x6A]),
        (6, &[0x3A, 0x00, 0x8C, 0x04, 0xC0, 0x06]),
        (21, &[0xA4, 0x01]),
        (77, b"102mm x 152mm"),
        (93, b"4\" x 6\""),
        (111, &[0x52, 0x07]),
        (115, &[0x24, 0x00]),
        (121, &[0x01, 0x24, 0x00]),
    ])
}

/// Official sample #4: Raster Command Reference RJ v1.06 p.38 (80 mm continuous, 203 dpi, 576 pins).
fn sample_rj_80mm_cont_203() -> [u8; MEDIA_BLOCK_LEN] {
    build_official_sample(&[
        (0, &[0x3F, 0x04, 0x50, 0x00, 0x00, 0x50]),
        (6, &[0x00, 0x00, 0x40, 0x02, 0x00, 0x00]),
        (21, &[0xB9, 0x01]),
        (77, b"80mm"),
        (93, b"3.15\""),
        (115, &[0x18, 0x00]),
        (121, &[0x00, 0x18, 0x00]),
    ])
}

/// Official sample #5: Raster Command Reference RJ v1.06 p.13 (RJ-4230B 102 x 152 mm, 203 dpi, 832 pins).
fn sample_rj4230b_102x152_203() -> [u8; MEDIA_BLOCK_LEN] {
    build_official_sample(&[
        (0, &[0x3F, 0x07, 0x66, 0x98, 0x00, 0x6A]),
        (6, &[0x16, 0x00, 0x14, 0x03, 0x63, 0x04]),
        (21, &[0xA4, 0x01]),
        (77, b"102mm x 152mm"),
        (93, b"4\" x 6\""),
        (111, &[0xF6, 0x04]),
        (115, &[0x30, 0x00]),
        (121, &[0x01, 0x30, 0x00]),
    ])
}

#[test]
fn parses_and_roundtrips_all_five_official_pdf_127b_samples() {
    let samples = [
        (
            "TD-2000 51x26 203dpi",
            sample_td2000_51x26_203(),
            51,
            26,
            33,
            382,
            157,
            229,
            24,
            MediaSensorMode::DieCut,
            4,
        ),
        (
            "TD-2300D 51x26 300dpi",
            sample_td2300d_51x26_300(),
            51,
            26,
            67,
            563,
            230,
            337,
            35,
            MediaSensorMode::DieCut,
            10,
        ),
        (
            "TD-4000D 102x152 300dpi",
            sample_td4000d_102x152_300(),
            102,
            152,
            58,
            1164,
            1728,
            1874,
            36,
            MediaSensorMode::DieCut,
            10,
        ),
        (
            "RJ 80mm cont 203dpi",
            sample_rj_80mm_cont_203(),
            80,
            0,
            0,
            576,
            0,
            0,
            24,
            MediaSensorMode::Continuous,
            4,
        ),
        (
            "RJ-4230B 102x152 203dpi",
            sample_rj4230b_102x152_203(),
            102,
            152,
            22,
            788,
            1123,
            1270,
            48,
            MediaSensorMode::DieCut,
            7,
        ),
    ];

    for (name, raw, w, l, left, img_w, img_l, pitch, margin, mode, erank) in samples {
        let parsed = parse_media_block(&raw).expect(name);
        assert_eq!(parsed.sensor_id, FIXED_SENSOR_ID, "{name}");
        assert_eq!(parsed.energy_rank, erank, "{name}");
        assert_eq!(parsed.width_mm, w, "{name}");
        assert_eq!(parsed.length_mm, l, "{name}");
        assert_eq!(parsed.pin_offset_left, left, "{name}");
        assert_eq!(parsed.image_area_width_dots, img_w, "{name}");
        assert_eq!(parsed.image_area_length_dots, img_l, "{name}");
        assert_eq!(parsed.label_pitch_dots, pitch, "{name}");
        assert_eq!(parsed.top_margin_dots, margin, "{name}");
        assert_eq!(parsed.bottom_margin_dots, margin, "{name}");
        assert_eq!(parsed.sensor_mode, mode, "{name}");

        let reencoded = encode_media_block(&parsed).expect(name);
        assert_eq!(reencoded, raw, "127B round-trip mismatch for {name}");

        let cmd = encode_media_command(&parsed).expect(name);
        assert_eq!(cmd.len(), MEDIA_COMMAND_LEN);
        assert_eq!(&cmd[..5], &MEDIA_COMMAND_PREFIX);
        assert_eq!(&cmd[5..], &raw);
        assert_eq!(parse_media_command(&cmd).expect(name), parsed, "{name}");
    }
}

#[test]
fn standard_paper_builder_matches_official_pdf_samples_byte_for_byte() {
    // Sample #3: TD-4550DNWB 102x152mm (paper_id 420) exact 127-byte match.
    let td4550 = find_model("TD-4550DNWB").unwrap();
    let paper_420_td = find_paper(td4550, 420).unwrap();
    let built_td4550 =
        encode_media_block(&build_media_block_from_standard_paper(td4550, paper_420_td).unwrap())
            .unwrap();
    assert_eq!(built_td4550, sample_td4000d_102x152_300());

    // Sample #4: RJ-3150 80mm continuous (paper_id 441) exact 127-byte match.
    let rj3150 = find_model("RJ-3150").unwrap();
    let paper_441_rj = find_paper(rj3150, 441).unwrap();
    let built_rj3150 =
        encode_media_block(&build_media_block_from_standard_paper(rj3150, paper_441_rj).unwrap())
            .unwrap();
    assert_eq!(built_rj3150, sample_rj_80mm_cont_203());

    // Sample #5: RJ-4230B 102x152mm (paper_id 420) exact 127-byte match.
    let rj4230 = find_model("RJ-4230B").unwrap();
    let paper_420_rj = find_paper(rj4230, 420).unwrap();
    let built_rj4230 =
        encode_media_block(&build_media_block_from_standard_paper(rj4230, paper_420_rj).unwrap())
            .unwrap();
    assert_eq!(built_rj4230, sample_rj4230b_102x152_203());

    // Sample #1: TD-2020 51x26mm (paper_id 422) matches all fields except PDF media_id 436 vs 422.
    let td2020 = find_model("TD-2020").unwrap();
    let paper_422_td2 = find_paper(td2020, 422).unwrap();
    let mut block_td2 = build_media_block_from_standard_paper(td2020, paper_422_td2).unwrap();
    block_td2.media_id = 436;
    assert_eq!(
        encode_media_block(&block_td2).unwrap(),
        sample_td2000_51x26_203()
    );

    // Sample #2: TD-2320D (300 dpi) 51x26mm geometry matches PDF sample byte-for-byte with rank 10.
    let td2320_300 = find_model("TD-2320D (300 dpi)").unwrap();
    let paper_422_td23 = find_paper(td2320_300, 422).unwrap();
    let mut block_td23 = build_media_block_from_standard_paper(td2320_300, paper_422_td23).unwrap();
    block_td23.energy_rank = 10;
    assert_eq!(
        encode_media_block(&block_td23).unwrap(),
        sample_td2300d_51x26_300()
    );
}

#[test]
fn custom_media_synthesis_and_roundtrip_cover_all_sensor_modes() {
    let rj4250 = find_model("RJ-4250WB").unwrap();
    let die_cut = build_media_block(
        rj4250,
        &MediaBlockParams {
            sensor_mode: MediaSensorMode::DieCut,
            width_mm: 101.6,
            length_mm: 152.4,
            top_margin_mm: 3.0,
            bottom_margin_mm: 3.0,
            left_margin_mm: 1.5,
            right_margin_mm: 1.5,
            gap_mm: 3.0,
            mark_offset_mm: 0.0,
            mark_height_mm: 0.0,
        },
    )
    .unwrap();
    assert_eq!(die_cut.energy_rank, 7);
    assert_eq!(die_cut.width_mm, 101);
    assert_eq!(die_cut.length_mm, 152);
    assert_eq!(die_cut.pin_offset_left, 22);
    assert_eq!(die_cut.image_area_width_dots, 788);
    assert_eq!(die_cut.top_margin_dots, 24);
    assert_eq!(die_cut.bottom_margin_dots, 24);
    assert_eq!(die_cut.metric_name, "101mm x 152mm");
    assert_eq!(die_cut.imperial_name, "4.0\" x 6.0\"");
    let raw = encode_media_block(&die_cut).unwrap();
    assert_eq!(parse_media_block(&raw).unwrap(), die_cut);

    // Black-mark mode preserves mark_offset_dots and mark_height_dots, pitch = length_dots.
    let td4420 = find_model("TD-4420DN").unwrap();
    let black_mark = build_media_block(
        td4420,
        &MediaBlockParams {
            sensor_mode: MediaSensorMode::BlackMark,
            width_mm: 60.0,
            length_mm: 40.0,
            top_margin_mm: 3.0,
            bottom_margin_mm: 3.0,
            left_margin_mm: 1.5,
            right_margin_mm: 1.5,
            gap_mm: 0.0,
            mark_offset_mm: 2.0,
            mark_height_mm: 5.0,
        },
    )
    .unwrap();
    assert_eq!(black_mark.energy_rank, 13);
    assert_eq!(black_mark.sensor_mode, MediaSensorMode::BlackMark);
    assert_eq!(black_mark.mark_offset_dots, 16);
    assert_eq!(black_mark.mark_height_dots, 40);
    assert_eq!(black_mark.label_pitch_dots, 320);
    let raw_bm = encode_media_block(&black_mark).unwrap();
    assert_eq!(parse_media_block(&raw_bm).unwrap(), black_mark);

    // Continuous mode writes zero length, image length, and pitch.
    let td2120 = find_model("TD-2120N").unwrap();
    let cont = build_media_block(
        td2120,
        &MediaBlockParams {
            sensor_mode: MediaSensorMode::Continuous,
            width_mm: 58.0,
            length_mm: 0.0,
            top_margin_mm: 3.0,
            bottom_margin_mm: 3.0,
            left_margin_mm: 1.5,
            right_margin_mm: 1.5,
            gap_mm: 0.0,
            mark_offset_mm: 0.0,
            mark_height_mm: 0.0,
        },
    )
    .unwrap();
    assert_eq!(cont.energy_rank, 4);
    assert_eq!(cont.length_mm, 0);
    assert_eq!(cont.image_area_length_dots, 0);
    assert_eq!(cont.label_pitch_dots, 0);
    assert_eq!(cont.metric_name, "58mm");
    let raw_cont = encode_media_block(&cont).unwrap();
    assert_eq!(parse_media_block(&raw_cont).unwrap(), cont);
}

#[test]
fn td2000_300dpi_synthesizes_confirmed_energy_ranks_and_accepts_explicit_blocks() {
    for name in ["TD-2030A", "TD-2130N", "TD-2135N", "TD-2135NWB"] {
        let model = find_model(name).unwrap();
        assert_eq!(
            default_energy_rank(model, MediaSensorMode::Continuous),
            Some(4),
            "{name}"
        );
        assert_eq!(
            default_energy_rank(model, MediaSensorMode::DieCut),
            Some(5),
            "{name}"
        );
        assert_eq!(
            default_energy_rank(model, MediaSensorMode::BlackMark),
            Some(5),
            "{name}"
        );

        let cont = build_media_block(
            model,
            &MediaBlockParams {
                sensor_mode: MediaSensorMode::Continuous,
                width_mm: 58.0,
                length_mm: 0.0,
                top_margin_mm: 3.0,
                bottom_margin_mm: 3.0,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: 0.0,
                mark_offset_mm: 0.0,
                mark_height_mm: 0.0,
            },
        )
        .unwrap();
        assert_eq!(cont.energy_rank, 4, "{name}");
        assert_eq!(
            parse_media_block(&encode_media_block(&cont).unwrap()).unwrap(),
            cont
        );

        let die = build_media_block(
            model,
            &MediaBlockParams {
                sensor_mode: MediaSensorMode::DieCut,
                width_mm: 50.0,
                length_mm: 30.0,
                top_margin_mm: 3.0,
                bottom_margin_mm: 3.0,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: 3.0,
                mark_offset_mm: 0.0,
                mark_height_mm: 0.0,
            },
        )
        .unwrap();
        assert_eq!(die.energy_rank, 5, "{name}");

        let bm = build_media_block(
            model,
            &MediaBlockParams {
                sensor_mode: MediaSensorMode::BlackMark,
                width_mm: 25.4,
                length_mm: 279.0,
                top_margin_mm: 3.0,
                bottom_margin_mm: 3.0,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: 0.0,
                mark_offset_mm: 0.0,
                mark_height_mm: 3.0,
            },
        )
        .unwrap();
        assert_eq!(bm.energy_rank, 5, "{name}");
        assert_eq!(bm.length_mm, 279, "{name}");

        // Standard papers: 51x26 (422) uses rank 4; other die-cut use rank 5; continuous uses 4.
        for (paper_id, expected_rank) in [(422, 4), (431, 5), (437, 5), (426, 4), (438, 4)] {
            let paper = find_paper(model, paper_id).unwrap();
            let blk = build_media_block_from_standard_paper(model, paper).unwrap();
            assert_eq!(blk.energy_rank, expected_rank, "{name} paper {paper_id}");
        }

        // Explicit official 127B block is still accepted.
        let mut raw = sample_td2300d_51x26_300();
        // Adjust pin_offset_left for 672-pin head: 54 + 564 + 54 = 672.
        raw[6..8].copy_from_slice(&54_u16.to_le_bytes());
        raw[8..10].copy_from_slice(&564_u16.to_le_bytes());
        let resolved = resolve_media(model, &MediaInfoInput::Raw127(raw)).unwrap();
        assert_eq!(resolved.printable_pins, 564);
        assert_eq!(resolved.pin_offset_right, 54);
        assert!(resolved.media_command.is_some());

        // Omitting unchanged media is also accepted.
        let omitted = resolve_media(
            model,
            &MediaInfoInput::OmitUnchanged {
                sensor_mode: MediaSensorMode::Continuous,
                width_mm: 58,
                length_mm: 0,
                printable_pins: 648,
                pin_offset_right: 12,
            },
        )
        .unwrap();
        assert!(omitted.media_command.is_none());
    }
}

#[test]
fn rounding_and_validation_reject_invalid_media_blocks() {
    assert_eq!(round_decimal_div(125, 1).unwrap(), 13);
    assert_eq!(round_decimal_div(124, 1).unwrap(), 12);
    assert_eq!(round_decimal_div(-125, 1).unwrap(), -13);
    assert_eq!(round_decimal_div(1234, 0).unwrap(), 1234);
    assert_eq!(round_decimal_div(23500, 3).unwrap(), 24);
    assert_eq!(round_decimal_div(23499, 3).unwrap(), 23);

    // Wrong length or bad header rejected.
    assert!(parse_media_block(&[0_u8; 126]).is_err());
    let mut bad_hdr = sample_rj_80mm_cont_203();
    bad_hdr[0] = 0x00;
    assert!(parse_media_block(&bad_hdr).is_err());

    // Non-zero reserved byte rejected.
    let mut bad_res = sample_rj_80mm_cont_203();
    bad_res[40] = 0x01;
    assert!(parse_media_block(&bad_res).is_err());

    // Unknown sensor mode rejected.
    let mut bad_mode = sample_rj_80mm_cont_203();
    bad_mode[121] = 0x05;
    assert!(parse_media_block(&bad_mode).is_err());

    // Preserves signed sensor_adjust bytes in round-trip.
    let mut with_adj = sample_td2000_51x26_203();
    with_adj[124] = (-3_i8) as u8;
    with_adj[125] = 4;
    let parsed_adj = parse_media_block(&with_adj).unwrap();
    assert_eq!(parsed_adj.sensor_adjust_1, -3);
    assert_eq!(parsed_adj.sensor_adjust_2, 4);
    assert_eq!(encode_media_block(&parsed_adj).unwrap(), with_adj);

    // Command prefix mismatch rejected.
    let mut bad_cmd = [0_u8; MEDIA_COMMAND_LEN];
    bad_cmd[5..].copy_from_slice(&sample_rj_80mm_cont_203());
    assert!(parse_media_command(&bad_cmd).is_err());

    // Invalid continuous block (non-zero length) rejected on encode.
    let mut invalid = MediaInfoBlock {
        sensor_id: FIXED_SENSOR_ID,
        energy_rank: 4,
        width_mm: 58,
        length_mm: 10,
        roll_width_mm: 58,
        pin_offset_left: 0,
        image_area_width_dots: 440,
        image_area_length_dots: 0,
        media_id: 0,
        metric_name: "58mm".into(),
        imperial_name: "2.3\"".into(),
        label_pitch_dots: 0,
        top_margin_dots: 24,
        mark_offset_dots: 0,
        mark_height_dots: 0,
        sensor_mode: MediaSensorMode::Continuous,
        bottom_margin_dots: 24,
        sensor_adjust_1: 0,
        sensor_adjust_2: 0,
        head_divide: 0,
        mark_no_check_value: 0,
        wire_sensor_mode_zero: false,
    };
    assert!(encode_media_block(&invalid).is_err());
    invalid.length_mm = 0;
    invalid.metric_name = "this name exceeds 16 bytes".into();
    assert!(encode_media_block(&invalid).is_err());

    // TD-4100N die-cut standard block encodes head_divide, mark_no_check_value, byte 121=0 and round-trips.
    let td4100 = find_model("TD-4100N").unwrap();
    let paper421 = find_paper(td4100, 421).unwrap();
    let block421 = build_media_block_from_standard_paper(td4100, paper421).unwrap();
    let raw421 = encode_media_block(&block421).unwrap();
    assert_eq!(raw421[12], 0x0A);
    assert_eq!(&raw421[113..115], &210_u16.to_le_bytes());
    assert_eq!(raw421[121], 0x00);
    let reparsed = parse_media_block(&raw421).unwrap();
    assert_eq!(reparsed, block421);
    assert_eq!(reparsed.sensor_mode, MediaSensorMode::DieCut);
}

#[test]
fn td2000_300dpi_paper_table_energy_ranks_sync_models_and_supplies_catalogues() {
    let expected_ranks = [
        (422u16, 4u8),
        (431, 5),
        (432, 5),
        (433, 5),
        (434, 5),
        (435, 5),
        (437, 5),
        (438, 4),
        (426, 4),
    ];
    let models_300 = ["TD-2030A", "TD-2130N", "TD-2135N", "TD-2135NWB"];

    for name in models_300 {
        let model = find_model(name).unwrap();
        let papers = super::papers::papers_for_model(model);
        assert_eq!(papers.len(), expected_ranks.len(), "{name}");
        for (paper_id, rank) in expected_ranks {
            let p = find_paper(model, paper_id).unwrap();
            assert_eq!(p.energy_rank, Some(rank), "{name} paper {paper_id}");
        }
    }

    // /api/models table: supported_media[*].synthesis_supported == true for all 4 TD-2000 300 dpi models.
    let models_json = crate::models::table();
    let entries = models_json.as_array().unwrap();
    for name in models_300 {
        let entry = entries
            .iter()
            .find(|m| m["adapter"] == "brother_tdrj" && m["model"] == name)
            .expect(name);
        let supported_media = entry["supported_media"].as_array().unwrap();
        assert_eq!(supported_media.len(), expected_ranks.len(), "{name}");
        assert!(
            supported_media
                .iter()
                .all(|m| m["synthesis_supported"] == true),
            "{name}: {supported_media:?}"
        );
    }

    // /api/supplies catalogue: native_specs[model].synthesis_supported == true for all 4 models.
    let supplies_json = crate::supplies::catalogue();
    let tdrj_media = supplies_json["manufacturers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["adapter"] == "brother_tdrj")
        .unwrap()["media"]
        .as_array()
        .unwrap();
    for name in models_300 {
        let mut count = 0usize;
        for entry in tdrj_media {
            if let Some(spec) = entry["native_specs"].get(name) {
                assert_eq!(
                    spec["synthesis_supported"], true,
                    "{name} supplies entry {:?}",
                    entry["name"]
                );
                count += 1;
            }
        }
        assert_eq!(count, expected_ranks.len(), "{name} supplies count");
    }
}
