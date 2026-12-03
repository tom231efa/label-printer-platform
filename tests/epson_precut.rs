//! Byte-for-byte protocol tests for Epson LabelWorks `pre_print_cut` across all 6 sub-family codecs.
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::protocol::epson::{
    self,
    options::{CutMode, EpsonOptions, precut},
};
use std::io::Cursor;

const OFFICIAL_C_COMMANDS: [[u8; 4]; 5] = [
    [1, 1, 1, 1],
    [2, 2, 1, 1],
    [1, 0, 1, 1],
    [2, 0, 1, 1],
    [0, 0, 0, 0],
];

fn make_png(width: u32, height: u32, ink_cols: &[u32]) -> Vec<u8> {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for &x in ink_cols {
        img.put_pixel(x, height / 2, Rgba([0, 0, 0, 255]));
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn extract_c_commands(data: &[u8]) -> Vec<[u8; 4]> {
    data.windows(10)
        .filter(|w| w.starts_with(b"\x1b{\x07C") && w[9] == b'}')
        .map(|w| [w[4], w[5], w[6], w[7]])
        .collect()
}

fn extract_page_l_t(data: &[u8]) -> Vec<(u32, u16)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 18 <= data.len() {
        if &data[i..i + 4] == b"\x1b{\x07L"
            && data[i + 9] == b'}'
            && &data[i + 10..i + 14] == b"\x1b{\x05T"
            && data[i + 17] == b'}'
        {
            let l = u32::from_le_bytes(data[i + 4..i + 8].try_into().unwrap());
            let t = u16::from_le_bytes(data[i + 14..i + 16].try_into().unwrap());
            out.push((l, t));
            i += 18;
        } else {
            i += 1;
        }
    }
    out
}

fn extract_pages(group_data: &[u8]) -> Vec<&[u8]> {
    // Pages begin at `\x1b{\x07L` and end at `0x0c` (FF), immediately followed by another page or PRINT_END (`\x1b{\x03@@}`).
    let mut starts = Vec::new();
    for (idx, win) in group_data.windows(4).enumerate() {
        if win == b"\x1b{\x07L" {
            starts.push(idx);
        }
    }
    let end_marker = group_data.len() - 6; // PRINT_END = 6 bytes
    starts
        .iter()
        .enumerate()
        .map(|(k, &start)| {
            let end = starts.get(k + 1).copied().unwrap_or(end_marker);
            assert_eq!(group_data[end - 1], 12, "page must end with FF");
            &group_data[start..end]
        })
        .collect()
}

fn status_for_model(model: &str, width_mm: u8) -> epson::EpsonStatus {
    let profile = epson::profile(model).unwrap();
    let tw = match profile.family {
        label_printer_platform::models::EpsonFamily::L2Pro100_12b => match width_mm {
            24 => 0x22,
            50 => 0x21,
            100 => 0x23,
            _ => unreachable!(),
        },
        _ => match width_mm {
            4 => 1,
            6 => 2,
            9 => 3,
            12 => 4,
            18 => 4,
            24 => 5,
            36 => 6,
            50 => 0x57,
            _ => 5,
        },
    };
    match profile.status_layout {
        label_printer_platform::models::EpsonStatusLayout::Binary78 => {
            let mut raw = [0u8; 78];
            raw[0] = 78;
            raw[3] = tw;
            epson::parse_status_20_78(model, &raw).unwrap()
        }
        label_printer_platform::models::EpsonStatusLayout::Binary20 => {
            let mut raw = [0u8; 20];
            raw[0] = 20;
            raw[3] = tw;
            epson::parse_status_20_78(model, &raw).unwrap()
        }
        label_printer_platform::models::EpsonStatusLayout::Binary12 => {
            epson::parse_status_12b(model, &[12, 0, 0, tw, 0, 0, 0, 0, 0, 5, 0, 0]).unwrap()
        }
        label_printer_platform::models::EpsonStatusLayout::Binary22 => {
            let mut raw = [0u8; 22];
            raw[0] = 22;
            raw[6] = tw;
            epson::parse_status_22b(model, &raw).unwrap()
        }
        label_printer_platform::models::EpsonStatusLayout::Binary8 => {
            epson::parse_status_8b(model, &[8, 0, 0, tw, 0, 0, 0, 0]).unwrap()
        }
        label_printer_platform::models::EpsonStatusLayout::AsciiBdcSt => {
            epson::parse_status_ascii_bdc_st(
                model,
                b"@BDC ST\r\nST:00;ER:00;TW:04;TR:00;EI:00;TO:00;                  \xff",
            )
            .unwrap()
        }
    }
}

#[test]
fn head_to_cutter_model_table_covers_auto_rewind_and_standard_models() {
    let expected = [
        ("LW-Z5000", 5.0_f64, 60_u32),
        ("LW-Z5010", 5.0, 60),
        ("LW-Z900", 5.0, 71),
        ("LW-PX900", 5.0, 71),
        ("LW-1000P", 10.0, 142),
        ("LW-600P", 10.0, 71),
        ("LW-C410", 10.0, 71),
        ("LW-900P", 10.0, 142),
        ("PEARLabel 270", 10.0, 107),
        ("LW-Z700", 10.0, 71),
        ("LW-C610", 10.0, 142),
        ("LW-C630", 10.0, 71),
        ("LW-C650", 10.0, 142),
        ("Pro100", 10.0, 119),
    ];
    for (model, mm, dots) in expected {
        let p = epson::profile(model).unwrap();
        assert!(
            (p.head_to_cutter_mm - mm).abs() < 1e-9,
            "{model}: expected {mm} mm, got {}",
            p.head_to_cutter_mm
        );
        assert_eq!(p.head_to_cutter_dots(), dots, "{model}");
    }
}

#[test]
fn all_six_codecs_pad_only_group_first_page_keep_official_c_and_match_planner() {
    assert!(EpsonOptions::default().pre_print_cut);
    let models = [
        ("LW-Z5000", 24u8),
        ("LW-1000P", 24),
        ("LW-Z900", 24),
        ("LW-600P", 24),
        ("LW-Z700", 24),
        ("LW-C630", 24),
        ("LW-C650", 24),
        ("Pro100", 24),
    ];
    for (model, width_mm) in models {
        let prof = epson::profile(model).unwrap();
        let st = status_for_model(model, width_mm);
        let height = epson::printable_height(prof, width_mm).unwrap();
        let min_lead = prof.head_to_cutter_dots();

        // Page 0 has ink at x=0 (0 leading blank); page 1 has ink at x=10 (10 leading blank).
        let p0 = make_png(40, height, &[0, 39]);
        let p1 = make_png(50, height, &[10, 49]);
        // Page 2 already has >= min_lead leading blank columns -> must add 0 padding.
        let p2 = make_png(min_lead + 20, height, &[min_lead + 5]);

        let opts_on = EpsonOptions::default();
        let opts_off = EpsonOptions {
            pre_print_cut: false,
            ..EpsonOptions::default()
        };

        let on = epson::encode_pages_with_status(model, &[&p0, &p1], width_mm, 1, &opts_on, &st)
            .unwrap();
        let off = epson::encode_pages_with_status(model, &[&p0, &p1], width_mm, 1, &opts_off, &st)
            .unwrap();

        // Command C must stay one of the 5 official SDK tuples.
        for c in extract_c_commands(&off.groups[0].data) {
            assert!(OFFICIAL_C_COMMANDS.contains(&c), "{model}: illegal C={c:?}");
        }
        assert_eq!(
            extract_c_commands(&off.groups[0].data),
            extract_c_commands(&on.groups[0].data),
            "{model}: C command must match official baseline"
        );

        // Page 0 padded by min_lead; page 1 byte-for-byte identical to ON baseline.
        let on_pages = extract_pages(&on.groups[0].data);
        let off_pages = extract_pages(&off.groups[0].data);
        assert_eq!(on_pages.len(), 2);
        assert_eq!(off_pages.len(), 2);
        assert_eq!(
            off_pages[1], on_pages[1],
            "{model}: page 1 must be untouched"
        );
        assert_eq!(
            extract_page_l_t(&off.groups[0].data),
            vec![(40 + min_lead, min_lead as u16), (50, 10)],
            "{model}: L/T mismatch"
        );
        assert_eq!(off.leading_pad_dots, vec![min_lead, 0], "{model}");
        assert_eq!(off.pre_print_cut_before, vec![false, false], "{model}");
        assert_eq!(on.leading_pad_dots, vec![0, 0], "{model}");
        assert_eq!(on.pre_print_cut_before, vec![true, false], "{model}");

        // Leading columns added to page 0 must be all-zero raster columns, followed by exact original columns.
        let stride = height.div_ceil(8) as usize;
        let col_bytes = 8 + stride;
        let added_bytes = min_lead as usize * col_bytes;
        assert_eq!(
            off_pages[0].len(),
            on_pages[0].len() + added_bytes,
            "{model}"
        );
        // Page header bytes before raster columns: L(10) + T(8) + optional sub-family headers.
        let header_len = on_pages[0].len() - (40 * col_bytes + 1);
        assert_eq!(
            &off_pages[0][header_len + added_bytes..],
            &on_pages[0][header_len..],
            "{model}: original columns + FF must remain byte-for-byte identical"
        );
        // Every prepended column must have all-zero pixel payload.
        for col_idx in 0..min_lead as usize {
            let start = header_len + col_idx * col_bytes;
            assert_eq!(&off_pages[0][start..start + 2], b"\x1b.", "{model}");
            assert!(
                off_pages[0][start + 8..start + col_bytes]
                    .iter()
                    .all(|&b| b == 0),
                "{model}: prepended column {col_idx} must be blank"
            );
        }

        // Planner with measured leading blanks matches encoder byte-for-byte.
        let blanks = precut::measure_pages_leading_blanks(
            model,
            &[p0.clone(), p1.clone()],
            width_mm,
            &opts_off,
            Some(&st),
        )
        .unwrap();
        assert_eq!(blanks, vec![0, 10], "{model}");
        let planned = epson::plan_pages_with_status_and_leading(
            model,
            &[(40, height, p0.len()), (50, height, p1.len())],
            &[0, 1],
            width_mm,
            1,
            &opts_off,
            &st,
            Some(&blanks),
        )
        .unwrap();
        assert_eq!(planned.encoded_bytes, off.encoded_bytes, "{model}");
        assert_eq!(planned.leading_pad_dots, off.leading_pad_dots, "{model}");
        assert_eq!(
            planned.pre_print_cut_before, off.pre_print_cut_before,
            "{model}"
        );

        // When existing leading blank >= min_lead, OFF produces exact byte-for-byte match with ON!
        let on_suff =
            epson::encode_pages_with_status(model, &[&p2], width_mm, 1, &opts_on, &st).unwrap();
        let off_suff =
            epson::encode_pages_with_status(model, &[&p2], width_mm, 1, &opts_off, &st).unwrap();
        assert_eq!(
            off_suff.groups[0].data, on_suff.groups[0].data,
            "{model}: sufficient leading blank must add nothing"
        );
        assert_eq!(off_suff.leading_pad_dots, vec![0], "{model}");
    }
}

#[test]
fn half_cut_every_n_copies_continuation_mirror_and_cache_isolation() {
    let model = "LW-Z5000";
    let width_mm = 24u8;
    let st = status_for_model(model, width_mm);
    let height = 240u32;
    let min_lead = 60u32; // 5.0 mm at 300 dpi

    // Page A: ink at x=15 and x=35 (width 50) -> unmirrored lead=15 (pad 45), mirrored lead=14 (pad 46).
    let page_a = make_png(50, height, &[15, 35]);
    let page_b = make_png(40, height, &[0, 39]);

    // 1. Half-cut ON (EachLabel and AfterJob): official C stays [2,2,1,1] / [2,0,1,1], only page 0 padded.
    for (cut_mode, expected_c) in [
        (CutMode::EachLabel, [2, 2, 1, 1]),
        (CutMode::AfterJob, [2, 0, 1, 1]),
    ] {
        let opts_on = EpsonOptions {
            cut_mode,
            half_cut: true,
            pre_print_cut: true,
            ..EpsonOptions::default()
        };
        let opts_off = EpsonOptions {
            pre_print_cut: false,
            ..opts_on.clone()
        };
        let on =
            epson::encode_pages_with_status(model, &[&page_a, &page_b], width_mm, 1, &opts_on, &st)
                .unwrap();
        let off = epson::encode_pages_with_status(
            model,
            &[&page_a, &page_b],
            width_mm,
            1,
            &opts_off,
            &st,
        )
        .unwrap();
        assert_eq!(extract_c_commands(&off.groups[0].data), vec![expected_c]);
        assert_eq!(off.leading_pad_dots, vec![min_lead - 15, 0]);
        assert_eq!(
            extract_page_l_t(&off.groups[0].data),
            vec![(50 + 45, 60), (40, 0)]
        );
        assert_eq!(
            extract_pages(&off.groups[0].data)[1],
            extract_pages(&on.groups[0].data)[1]
        );
    }

    // 2. Copies > 1 of the SAME source slice: ONLY copy 1 (index 0) is padded; copies 2..3 stay unpadded!
    let copies_opts = EpsonOptions {
        cut_mode: CutMode::EachLabel,
        pre_print_cut: false,
        ..EpsonOptions::default()
    };
    let on_single = epson::encode_pages_with_status(
        model,
        &[&page_a],
        width_mm,
        1,
        &EpsonOptions::default(),
        &st,
    )
    .unwrap();
    let off_copies =
        epson::encode_pages_with_status(model, &[&page_a], width_mm, 3, &copies_opts, &st).unwrap();
    assert_eq!(off_copies.groups.len(), 1);
    assert_eq!(off_copies.leading_pad_dots, vec![45, 0, 0]);
    let copy_pages = extract_pages(&off_copies.groups[0].data);
    let baseline_a = extract_pages(&on_single.groups[0].data)[0];
    assert_ne!(copy_pages[0], baseline_a);
    assert_eq!(copy_pages[1], baseline_a);
    assert_eq!(copy_pages[2], baseline_a);

    // 3. EveryN with same page slice across groups: group-leading copies padded, non-leading unpadded!
    let every_n_opts = EpsonOptions {
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(2),
        pre_print_cut: false,
        ..EpsonOptions::default()
    };
    let every_n = epson::encode_pages_with_status(
        model,
        &[&page_a, &page_a, &page_a, &page_a, &page_a],
        width_mm,
        1,
        &every_n_opts,
        &st,
    )
    .unwrap();
    assert_eq!(every_n.groups.len(), 3);
    assert_eq!(every_n.leading_pad_dots, vec![45, 0, 45, 0, 45]);
    assert_eq!(
        extract_pages(&every_n.groups[0].data)[0],
        extract_pages(&every_n.groups[1].data)[0]
    );
    assert_eq!(extract_pages(&every_n.groups[0].data)[1], baseline_a);
    assert_eq!(extract_pages(&every_n.groups[1].data)[1], baseline_a);
    assert_eq!(
        extract_pages(&every_n.groups[2].data)[0],
        extract_pages(&every_n.groups[0].data)[0]
    );

    // 4. EveryN continuation with cut_first_group_n = 1 on 4 pages -> groups [0], [1, 2], [3].
    let cont_opts = EpsonOptions {
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(2),
        cut_first_group_n: Some(1),
        pre_print_cut: false,
        ..EpsonOptions::default()
    };
    let cont = epson::encode_pages_with_status(
        model,
        &[&page_a, &page_b, &page_a, &page_b],
        width_mm,
        1,
        &cont_opts,
        &st,
    )
    .unwrap();
    assert_eq!(cont.groups.len(), 3);
    assert_eq!(cont.leading_pad_dots, vec![45, 60, 0, 60]);
    for g in &cont.groups {
        assert_eq!(extract_c_commands(&g.data), vec![[1, 0, 1, 1]]);
    }

    // 5. Mirror = true measures leading blank from the mirrored send order (right side of source PNG).
    let mirror_opts = EpsonOptions {
        mirror: true,
        pre_print_cut: false,
        ..EpsonOptions::default()
    };
    let mirrored =
        epson::encode_pages_with_status(model, &[&page_a], width_mm, 1, &mirror_opts, &st).unwrap();
    // Width 50, rightmost ink at x=35 => 50 - 1 - 35 = 14 leading blank cols => extra pad = 60 - 14 = 46.
    assert_eq!(mirrored.leading_pad_dots, vec![46]);
    assert_eq!(extract_page_l_t(&mirrored.groups[0].data), vec![(96, 60)]);
}

#[test]
fn rejects_none_cut_fixed_length_die_cut_and_max_length_overflow() {
    // 1. CutMode::None + pre_print_cut=false must fail.
    let none_opts = EpsonOptions {
        cut_mode: CutMode::None,
        pre_print_cut: false,
        ..EpsonOptions::default()
    };
    assert!(none_opts.validate(1, 1).is_err());

    // 2. Fixed-length big-roll die-cut on LW-Z5000 (TR=151, BTK=102).
    let mut br_raw = [0u8; 78];
    br_raw[0] = 78;
    br_raw[3] = 0x57;
    br_raw[4] = 151;
    br_raw[20] = 0x10;
    br_raw[33] = 1;
    br_raw[59..61].copy_from_slice(&102u16.to_be_bytes());
    br_raw[61] = 2;
    let br_st = epson::parse_status_20_78("LW-Z5000", &br_raw).unwrap();
    let off_opts = EpsonOptions {
        pre_print_cut: false,
        ..EpsonOptions::default()
    };
    assert!(off_opts.validate_media(&br_st).is_err());
    let br_png = make_png(273, 126, &[0]);
    assert!(
        epson::encode_pages_with_status("LW-Z5000", &[&br_png], 50, 1, &off_opts, &br_st).is_err()
    );

    // 3. Fixed-length 36 mm die-cut on LW-Z900 (TR=96).
    let mut z9_raw = [0u8; 20];
    z9_raw[0] = 20;
    z9_raw[3] = 6;
    z9_raw[4] = 96;
    let z9_st = epson::parse_status_20_78("LW-Z900", &z9_raw).unwrap();
    assert!(off_opts.validate_media(&z9_st).is_err());
    let z9_png = make_png(354, 354, &[10]);
    assert!(
        epson::encode_pages_with_status("LW-Z900", &[&z9_png], 36, 1, &off_opts, &z9_st).is_err()
    );

    // 4. Fixed-length pre-cut and die-cut on Pro100.
    let pro_pre =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x23, 0, 0, 0, 0, 0x80, 5, 0, 0]).unwrap();
    assert!(off_opts.validate_media(&pro_pre).is_err());
    let pro_dc =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x23, 86, 0, 0, 0, 0, 5, 0, 0]).unwrap();
    assert!(off_opts.validate_media(&pro_dc).is_err());

    // 5. Continuous page near max_length_dots: padding pushes over max -> rejected;
    //    if existing leading blank is already >= min_lead -> accepted!
    let z5 = epson::profile("LW-Z5000").unwrap();
    let max_len = epson::max_length_dots(z5);
    let st = status_for_model("LW-Z5000", 24);
    let too_long_when_padded = make_png(max_len, 240, &[0]);
    let err = epson::encode_pages_with_status(
        "LW-Z5000",
        &[&too_long_when_padded],
        24,
        1,
        &off_opts,
        &st,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("关闭打印前裁切后标签超长"),
        "unexpected overflow error: {err}"
    );
    let fits_with_existing_margin = make_png(max_len, 240, &[z5.head_to_cutter_dots()]);
    let ok = epson::encode_pages_with_status(
        "LW-Z5000",
        &[&fits_with_existing_margin],
        24,
        1,
        &off_opts,
        &st,
    )
    .unwrap();
    assert_eq!(ok.leading_pad_dots, vec![0]);
}
