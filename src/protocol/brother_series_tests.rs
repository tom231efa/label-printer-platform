//! The PT-E550W / P750W series through the shared encoder: only what its reference documents.
use super::options::{PrintOptions, Resolution};
use super::tests::{frame, png};
use super::*;
use crate::models::brother::{E550, P900};

fn e550() -> PrintOptions {
    PrintOptions {
        series: &E550,
        ..Default::default()
    }
}

/// Everything before the first raster line of a page that starts a job.
fn head(page: &[u8], invalidate: usize) -> &[u8] {
    &page[invalidate + 6..invalidate + 6 + 32]
}

/// A PT-P750W status block: model "h", bytes 6 and 7 reserved.
fn p750w(width: u8, kind: u8) -> BrotherStatus {
    let mut block = frame(0);
    block[4] = 0x68;
    block[6] = 0;
    block[10] = width;
    block[11] = kind;
    block[24] = 1;
    block[25] = 8;
    parse_status(&block).unwrap()
}

#[test]
fn a_page_uses_the_head_and_the_limits_of_its_series() {
    // 24 mm fills all 128 pins of the head; 12 mm prints 70 pins after 29 skipped ones.
    // PT-E550W / PT-P750W emit TIFF PackBits (`4D 02` + `Z`) per official Brother apps.
    for (width, height, first_pin) in [(24_u8, 128_u32, 0_u32), (12, 70, 29)] {
        let source = png(40, height, &[(0, 0, [0, 0, 0, 255])]);
        let job = encode_job(&[&source], width, &e550()).unwrap();
        let page = &job.pages[0];
        assert!(page[..100].iter().all(|byte| *byte == 0));
        assert_eq!(&page[100..106], &[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
        let head = head(page, 100);
        // Width and recovery are valid; the media kind is not named.
        assert_eq!(&head[..7], &[0x1b, 0x69, 0x7a, 0x84, 0x00, width, 0]);
        assert_eq!(u32::from_le_bytes(head[7..11].try_into().unwrap()), 40);
        assert_eq!(head[11], 0, "a single page is the starting page");
        assert_eq!(&head[30..32], &[0x4d, 0x02], "TIFF PackBits enabled");
        let mut raw_line = [0_u8; 16];
        raw_line[(first_pin / 8) as usize] = 0x80 >> (first_pin % 8);
        let packed = packbits::encode_line(&raw_line).unwrap();
        let line0_end = 106 + 32 + 3 + packed.len();
        assert_eq!(page[106 + 32], 0x47);
        assert_eq!(
            u16::from_le_bytes([page[106 + 33], page[106 + 34]]) as usize,
            packed.len()
        );
        assert_eq!(&page[106 + 35..line0_end], packed.as_slice());
        // Remaining 39 blank lines emit single-byte `Z` (0x5A).
        assert_eq!(&page[line0_end..line0_end + 39], &[0x5a_u8; 39]);
        assert_eq!(page.len(), line0_end + 39 + 1);
        assert_eq!(*page.last().unwrap(), 0x1a);
    }
}

#[test]
fn page_positions_are_only_first_and_other() {
    let source = png(40, 70, &[]);
    let job = encode_job(&[&source, &source, &source], 12, &e550()).unwrap();
    let positions: Vec<u8> = job
        .pages
        .iter()
        .enumerate()
        .map(|(index, page)| page[if index == 0 { 106 + 11 } else { 11 }])
        .collect();
    assert_eq!(positions, [0, 1, 1]);
    assert_eq!(
        job.pages
            .iter()
            .map(|p| *p.last().unwrap())
            .collect::<Vec<_>>(),
        [0x0c, 0x0c, 0x1a]
    );
    // The series verified on a device keeps marking its last page.
    let wide = png(57, 150, &[]);
    let job = encode_job(&[&wide, &wide], 12, &PrintOptions::default()).unwrap();
    assert_eq!((job.pages[0][206 + 11], job.pages[1][11]), (0, 2));
}

#[test]
fn modes_and_limits_the_series_does_not_document_are_refused() {
    for resolution in [Resolution::HighSpeed, Resolution::HighQuality] {
        let options = PrintOptions {
            resolution,
            ..e550()
        };
        assert!(options.validate().is_err(), "{resolution:?}");
    }
    let fine = PrintOptions {
        resolution: Resolution::HighResolution,
        margin_dots: 28,
        ..e550()
    };
    assert_eq!(fine.feed().unwrap().dpi, 360);
    assert_eq!(fine.raster_limits().unwrap(), (60, 14_172 - 56));
    // High resolution names no special media kind here.
    assert_eq!(fine.print_media(), (0x84, 0x00));
    assert_eq!(e550().raster_limits().unwrap(), (31, 7_086 - 28));
    assert!(
        PrintOptions {
            margin_dots: 901,
            ..e550()
        }
        .validate()
        .is_err()
    );
    assert!(
        PrintOptions {
            cut_every: 100,
            ..e550()
        }
        .validate()
        .is_err()
    );
    assert!(
        PrintOptions {
            cut_every: 99,
            ..e550()
        }
        .validate()
        .is_ok()
    );
    // The official editor stops at 99 for the PT-P900 series as well.
    assert!(
        PrintOptions {
            cut_every: 100,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    // 36 mm tape does not fit the head; fabric tape is supported on E550 / E800T / P900, refused on PT-9800PCN.
    assert!(encode_job(&[&png(40, 454, &[])], 36, &e550()).is_err());
    let fabric = PrintOptions {
        expected_media_type: Some(0x04),
        special_tape_no_cut: true,
        auto_cut: false,
        cut_every: 0,
        ..e550()
    };
    assert!(fabric.validate().is_ok());
    assert!(
        PrintOptions {
            series: &crate::models::brother::E800T,
            ..fabric.clone()
        }
        .validate()
        .is_ok()
    );
    assert!(
        PrintOptions {
            series: &crate::models::brother::PT9800,
            ..fabric.clone()
        }
        .validate()
        .is_err()
    );
    assert!(
        PrintOptions {
            series: &P900,
            ..fabric
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn a_job_is_only_sent_to_a_model_of_its_series() {
    e550().validate_for_status(&p750w(12, 1), 12).unwrap();
    // The PT-P950NW block belongs to another series, and the other way round.
    let mut block = frame(0);
    block[10] = 12;
    let p950nw = parse_status(&block).unwrap();
    assert!(e550().validate_for_status(&p950nw, 12).is_err());
    assert!(
        PrintOptions::default()
            .validate_for_status(&p750w(12, 1), 12)
            .is_err()
    );
    // Without a power-source byte, high resolution is not tied to the AC adapter.
    let fine = PrintOptions {
        resolution: Resolution::HighResolution,
        margin_dots: 28,
        ..e550()
    };
    fine.validate_for_status(&p750w(12, 1), 12).unwrap();
    // A width the model does not take, or a loaded width that differs, stops the job.
    assert!(e550().validate_for_status(&p750w(36, 1), 36).is_err());
    assert!(e550().validate_for_status(&p750w(18, 1), 12).is_err());
}
