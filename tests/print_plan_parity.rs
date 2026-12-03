use image::{DynamicImage, GrayImage, ImageFormat};
use label_printer_platform::{
    models::brother::{D800, E550, P900, PT9800},
    print_settings::{PrintSettings, output_order},
    protocol::{brother, epson},
};
use std::io::Cursor;

fn bool_cases<const N: usize>() -> impl Iterator<Item = [bool; N]> {
    (0..1usize << N).map(|mask| std::array::from_fn(|bit| mask & (1 << bit) != 0))
}

fn pages(widths: [u32; 2], height: u32) -> [Vec<u8>; 2] {
    widths.map(|width| {
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageLuma8(GrayImage::new(width, height))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        png.into_inner()
    })
}

fn order(reverse_order: bool, collate: bool) -> Vec<usize> {
    output_order(
        2,
        2,
        &PrintSettings {
            reverse_order,
            collate,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn brother_plan_matches_wire_page_order_bytes_and_cuts_across_series() {
    use brother::options::{PrintOptions, Resolution::*};
    for series in [&P900, &D800, &E550, &PT9800] {
        let height = series.tape(4).unwrap().0;
        let widths = [120, 121];
        let png = pages(widths, height);
        let meta = std::array::from_fn::<_, 2, _>(|i| (widths[i], height, png[i].len()));
        for resolution in [Standard, HighResolution, HighSpeed, HighQuality] {
            for (auto_cut, cut_every) in [(false, 0), (true, 1), (true, 2)] {
                for [
                    half_cut,
                    chain,
                    special_tape_no_cut,
                    mirror,
                    reverse,
                    collate,
                ] in bool_cases()
                {
                    let options = PrintOptions {
                        series,
                        resolution,
                        margin_dots: 28,
                        auto_cut,
                        cut_every,
                        half_cut,
                        chain,
                        special_tape_no_cut,
                        mirror,
                        ..Default::default()
                    };
                    let order = order(reverse, collate);
                    let refs: Vec<_> = order.iter().map(|&i| png[i].as_slice()).collect();
                    let plan = brother::plan_job(&meta, &order, 4, &options);
                    let wire = brother::encode_job(&refs, 4, &options);
                    assert_eq!(plan.is_ok(), wire.is_ok(), "{options:?}");
                    if let (Ok(plan), Ok(wire)) = (plan, wire) {
                        assert_eq!(wire.pages.len(), order.len());
                        let wire_bytes: usize = wire.pages.iter().map(Vec::len).sum();
                        if matches!(
                            series.family,
                            label_printer_platform::models::BrotherFamily::PtGE550
                                | label_printer_platform::models::BrotherFamily::PtG9800
                        ) {
                            assert!(wire_bytes <= plan.encoded_bytes);
                            assert_eq!(wire.encoded_bytes, wire_bytes);
                        } else {
                            assert_eq!(plan.encoded_bytes, wire_bytes);
                        }
                        assert_eq!(plan.cut_after, wire.cut_after);
                        assert_eq!(plan.half_cut_after, wire.half_cut_after);
                        for (i, page) in wire.pages.iter().enumerate() {
                            let start = if i == 0 {
                                series.invalidate_bytes + 6
                            } else {
                                0
                            };
                            if series.family
                                == label_printer_platform::models::BrotherFamily::PtG9800
                            {
                                assert_eq!(&page[start..start + 3], b"\x1bic");
                                assert_eq!(page[start + 5], 4);
                            } else {
                                assert_eq!(
                                    page[start + 7..start + 11],
                                    widths[order[i]].to_le_bytes()
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn epson_plan_matches_wire_page_order_bytes_and_cuts_across_command_levels() {
    use epson::options::{CutMode, EpsonOptions, Speed};
    for model in ["LW-1000P", "LW-Z5000"] {
        let height = epson::printable_height(epson::profile(model).unwrap(), 12).unwrap();
        let widths = [2, 3];
        let png = pages(widths, height);
        let meta = std::array::from_fn::<_, 2, _>(|i| (widths[i], height, png[i].len()));
        for speed in [Speed::High, Speed::Middle, Speed::Low] {
            for cut_mode in [
                CutMode::None,
                CutMode::EachLabel,
                CutMode::AfterJob,
                CutMode::EveryN,
            ] {
                for [
                    half_cut,
                    half_cut_continuous,
                    half_cut_error_detection,
                    drop_stop,
                    mirror,
                    reverse,
                    collate,
                ] in bool_cases()
                {
                    let options = EpsonOptions {
                        speed,
                        cut_mode,
                        cut_every_n: (cut_mode == CutMode::EveryN).then_some(3),
                        half_cut,
                        half_cut_continuous,
                        half_cut_error_detection,
                        drop_stop,
                        mirror,
                        ..Default::default()
                    };
                    let order = order(reverse, collate);
                    let refs: Vec<_> = order.iter().map(|&i| png[i].as_slice()).collect();
                    let plan = epson::plan_pages(model, &meta, &order, 12, 1, &options);
                    let wire = epson::encode_pages(model, &refs, 12, 1, &options);
                    assert_eq!(plan.is_ok(), wire.is_ok(), "{model} {options:?}");
                    if let (Ok(plan), Ok(wire)) = (plan, wire) {
                        assert_eq!(
                            plan.encoded_bytes,
                            wire.groups.iter().map(|g| g.data.len()).sum::<usize>()
                        );
                        assert_eq!(plan.cut_after, wire.cut_after);
                        assert_eq!(plan.half_cut_after, wire.half_cut_after);
                        assert_eq!(plan.warnings, wire.warnings);
                        let printed: Vec<_> = wire
                            .groups
                            .iter()
                            .flat_map(|g| {
                                g.data
                                    .windows(8)
                                    .filter(|w| w.starts_with(b"\x1b{\x07L"))
                                    .map(|w| u32::from_le_bytes(w[4..8].try_into().unwrap()))
                            })
                            .collect();
                        assert_eq!(
                            printed,
                            order.iter().map(|&i| widths[i]).collect::<Vec<_>>()
                        );
                    }
                }
            }
        }
    }
}

/// Simulates a Brother printer's per-sequence cut state machine directly from encoded wire pages.
fn brother_wire_cuts(pages: &[Vec<u8>], invalidate_bytes: usize) -> (Vec<bool>, Vec<bool>) {
    let mut full = Vec::with_capacity(pages.len());
    let mut half = Vec::with_capacity(pages.len());
    let mut seq_page = 0usize;
    for page in pages {
        let mut offset = 0usize;
        if page.len() >= invalidate_bytes + 6
            && page[..invalidate_bytes].iter().all(|&b| b == 0)
            && &page[invalidate_bytes..invalidate_bytes + 6] == b"\x1b@\x1bia\x01"
        {
            offset = invalidate_bytes + 6;
            seq_page = 0;
        }
        let info_len = if &page[offset..offset + 3] == b"\x1bic" {
            8
        } else {
            assert_eq!(&page[offset..offset + 3], b"\x1biz");
            13
        };
        let p = offset + info_len;
        assert_eq!(&page[p..p + 3], b"\x1biM");
        assert_eq!(&page[p + 4..p + 7], b"\x1biA");
        assert_eq!(&page[p + 8..p + 11], b"\x1biK");
        let various = page[p + 3];
        let cut_every = page[p + 7];
        let advanced = page[p + 11];
        let term = *page.last().unwrap();
        let auto_cut = various & 0x40 != 0;
        let half_cut = advanced & 0x04 != 0;
        let no_chain = advanced & 0x08 != 0;
        let special_no_cut = advanced & 0x10 != 0;
        seq_page += 1;
        let seq_end = term == 0x1a;
        assert!(term == 0x0c || seq_end);
        let delivered = !seq_end || no_chain;
        let periodic = auto_cut && cut_every > 0 && seq_page.is_multiple_of(usize::from(cut_every));
        full.push(!special_no_cut && delivered && (periodic || (seq_end && no_chain)));
        half.push(!special_no_cut && half_cut && delivered);
        if seq_end {
            seq_page = 0;
        }
    }
    (full, half)
}

#[test]
fn brother_leading_short_group_plan_matches_wire_bytes_and_simulated_cuts() {
    use brother::options::PrintOptions;
    for series in [&P900, &D800, &E550, &PT9800] {
        let height = series.tape(12).unwrap().0;
        let widths = [120, 121];
        let png = pages(widths, height);
        let meta = std::array::from_fn::<_, 2, _>(|i| (widths[i], height, png[i].len()));
        for cut_every in [2u8, 3, 4] {
            for first in 1..cut_every {
                for count in [1usize, usize::from(first), usize::from(first) + 1, 7] {
                    let order: Vec<usize> = (0..count).map(|i| i % 2).collect();
                    let refs: Vec<_> = order.iter().map(|&i| png[i].as_slice()).collect();
                    for [half_cut, chain] in bool_cases() {
                        let options = PrintOptions {
                            series,
                            margin_dots: 28,
                            auto_cut: true,
                            cut_every,
                            cut_first_group: Some(first),
                            half_cut,
                            chain,
                            ..Default::default()
                        };
                        let plan = brother::plan_job(&meta, &order, 12, &options).unwrap();
                        let wire = brother::encode_job(&refs, 12, &options).unwrap();
                        assert_eq!(wire.pages.len(), count);
                        let wire_bytes: usize = wire.pages.iter().map(Vec::len).sum();
                        if matches!(
                            series.family,
                            label_printer_platform::models::BrotherFamily::PtGE550
                                | label_printer_platform::models::BrotherFamily::PtG9800
                        ) {
                            assert!(wire_bytes <= plan.encoded_bytes);
                            assert_eq!(wire.encoded_bytes, wire_bytes);
                        } else {
                            assert_eq!(plan.encoded_bytes, wire_bytes);
                        }
                        assert_eq!(plan.cut_after, wire.cut_after);
                        assert_eq!(plan.half_cut_after, wire.half_cut_after);
                        let (wire_full, wire_half) =
                            brother_wire_cuts(&wire.pages, series.invalidate_bytes);
                        assert_eq!(
                            wire_full, plan.cut_after,
                            "series={} N={} F={} count={} chain={}",
                            series.name, cut_every, first, count, chain
                        );
                        assert_eq!(
                            wire_half, plan.half_cut_after,
                            "series={} N={} F={} count={} chain={} half={}",
                            series.name, cut_every, first, count, chain, half_cut
                        );
                    }
                }
            }
        }
        // Invalid leading group sizes are rejected by both planner and encoder.
        for bad_first in [0u8, 3, 4] {
            let bad = PrintOptions {
                series,
                margin_dots: 28,
                auto_cut: true,
                cut_every: 3,
                cut_first_group: Some(bad_first),
                ..Default::default()
            };
            assert!(brother::plan_job(&meta, &[0, 1], 12, &bad).is_err());
            assert!(brother::encode_job(&[&png[0], &png[1]], 12, &bad).is_err());
        }
    }
}

#[test]
fn epson_leading_short_group_plan_matches_wire_groups_bytes_and_cuts() {
    use epson::options::{CutMode, EpsonOptions};
    for model in ["LW-1000P", "LW-Z5000"] {
        let height = epson::printable_height(epson::profile(model).unwrap(), 12).unwrap();
        let widths = [2, 3];
        let png = pages(widths, height);
        let meta = std::array::from_fn::<_, 2, _>(|i| (widths[i], height, png[i].len()));
        for cut_every in [2u16, 3, 4] {
            for first in 1..cut_every {
                for count in [1usize, usize::from(first), usize::from(first) + 1, 7] {
                    let order: Vec<usize> = (0..count).map(|i| i % 2).collect();
                    let refs: Vec<_> = order.iter().map(|&i| png[i].as_slice()).collect();
                    let options = EpsonOptions {
                        cut_mode: CutMode::EveryN,
                        cut_every_n: Some(cut_every),
                        cut_first_group_n: Some(first),
                        ..Default::default()
                    };
                    let plan = epson::plan_pages(model, &meta, &order, 12, 1, &options).unwrap();
                    let wire = epson::encode_pages(model, &refs, 12, 1, &options).unwrap();
                    assert_eq!(
                        plan.encoded_bytes,
                        wire.groups.iter().map(|g| g.data.len()).sum::<usize>()
                    );
                    assert_eq!(plan.cut_after, wire.cut_after);
                    assert_eq!(plan.half_cut_after, wire.half_cut_after);
                    assert_eq!(plan.warnings, wire.warnings);
                    // Reconstruct wire cuts directly from AfterJob groups (C=[1,0,1,1] + PrintEnd).
                    let mut wire_cuts = Vec::with_capacity(count);
                    for g in &wire.groups {
                        assert!(
                            g.data
                                .windows(10)
                                .any(|w| w == b"\x1b{\x07C\x01\x00\x01\x01F}")
                        );
                        assert!(g.data.ends_with(b"\x1b{\x03@@}"));
                        let n = usize::from(g.expected_pages);
                        wire_cuts.extend((0..n).map(|i| i + 1 == n));
                    }
                    assert_eq!(
                        wire_cuts, plan.cut_after,
                        "model={model} N={cut_every} F={first} count={count}"
                    );
                }
            }
        }
        for bad_first in [0u16, 3, 4] {
            let bad = EpsonOptions {
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(3),
                cut_first_group_n: Some(bad_first),
                ..Default::default()
            };
            assert!(epson::plan_pages(model, &meta, &[0, 1], 12, 1, &bad).is_err());
            assert!(epson::encode_pages(model, &[&png[0], &png[1]], 12, 1, &bad).is_err());
        }
    }
}
