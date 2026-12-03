use super::options::{CutMode, EpsonOptions, HALF_CUT_36MM_TO_REASON};
use super::tests::{encode_pages, png};
use super::*;

#[test]
fn driver_error_detection_is_independent_of_sdk_continuous_halfcut() {
    let source = png(16, 240, &[]);
    assert!(!EpsonOptions::default().half_cut_error_detection);
    for detect in [false, true] {
        for continuous in [false, true] {
            let options = EpsonOptions {
                half_cut: true,
                half_cut_continuous: continuous,
                half_cut_error_detection: detect,
                ..EpsonOptions::default()
            };
            let plan = encode_pages(&[&source, &source], 24, 1, &options).unwrap();
            let data = &plan.groups[0].data;
            assert_eq!(&data[26..33], b"\x1b{\x04Y\0Y}");
            let expected = [
                0x1b,
                b'{',
                4,
                b'v',
                u8::from(detect),
                b'v' + u8::from(detect),
                b'}',
            ];
            assert_eq!(&data[33..40], &expected);
            assert_eq!(data.windows(4).filter(|x| *x == b"\x1b{\x04v").count(), 1);
            let command = [
                0x1b,
                b'{',
                4,
                b'X',
                u8::from(continuous),
                b'X' + u8::from(continuous),
                b'}',
            ];
            assert_eq!(data.windows(7).filter(|x| *x == command).count(), 2);
            assert_eq!(plan.cut_after, [true, true]);
            assert_eq!(plan.encoded_bytes, data.len());
        }
    }
}

#[test]
fn error_detection_is_explicit_for_each_group_and_never_overrides_media_cut_limits() {
    let source = png(16, 240, &[]);
    let options = EpsonOptions {
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(2),
        half_cut_error_detection: true,
        ..EpsonOptions::default()
    };
    let plan = encode_pages(&[&source, &source, &source], 24, 1, &options).unwrap();
    assert_eq!(plan.groups.len(), 2);
    assert_eq!(plan.cut_after, [false, true, true]);
    assert_eq!(
        plan.encoded_bytes,
        plan.groups.iter().map(|g| g.data.len()).sum::<usize>()
    );
    for group in &plan.groups {
        assert_eq!(&group.data[26..33], b"\x1b{\x04Y\0Y}");
        assert_eq!(&group.data[33..40], b"\x1b{\x04v\x01w}");
    }
    let mut raw = [0_u8; 78];
    raw[0] = 78;
    raw[3] = 5;
    raw[22] = 0x10;
    let media = parse_status("LW-Z5000", &raw).unwrap();
    let invalid = EpsonOptions {
        half_cut: true,
        half_cut_error_detection: true,
        ..EpsonOptions::default()
    };
    assert!(invalid.validate_media(&media).is_err());
}

#[test]
fn drop_stop_emits_y_after_c_and_enforces_cut_half_cut_and_winder_exclusions() {
    let source = png(16, 240, &[]);
    assert!(!EpsonOptions::default().drop_stop);
    for model in ["LW-Z5000", "LW-Z5010"] {
        let off = super::encode_pages(model, &[&source], 24, 1, &EpsonOptions::default()).unwrap();
        assert_eq!(
            &off.groups[0].data[26..33],
            &[0x1b, 0x7b, 0x04, 0x59, 0x00, 0x59, 0x7d]
        );
        let on = super::encode_pages(
            model,
            &[&source],
            24,
            1,
            &EpsonOptions {
                drop_stop: true,
                ..EpsonOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            &on.groups[0].data[26..33],
            &[0x1b, 0x7b, 0x04, 0x59, 0x01, 0x5a, 0x7d]
        );
        assert_eq!(&on.groups[0].data[16..26], b"\x1b{\x07C\x01\x01\x01\x01G}");
        assert_eq!(&on.groups[0].data[33..40], b"\x1b{\x04v\0v}");
        assert!(on.warnings.iter().any(|w| w.contains("等待取下标签")));
    }
    // Drop stop is only valid with EachLabel full cut and half_cut disabled.
    for invalid in [
        EpsonOptions {
            drop_stop: true,
            cut_mode: CutMode::AfterJob,
            ..EpsonOptions::default()
        },
        EpsonOptions {
            drop_stop: true,
            cut_mode: CutMode::None,
            ..EpsonOptions::default()
        },
        EpsonOptions {
            drop_stop: true,
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(2),
            ..EpsonOptions::default()
        },
        EpsonOptions {
            drop_stop: true,
            half_cut: true,
            ..EpsonOptions::default()
        },
    ] {
        let error = encode_pages(&[&source], 24, 1, &invalid).unwrap_err();
        assert!(error.to_string().contains("智能感应裁切"), "{error}");
    }
    // Installed tape winder (TWS == 1) forbids drop stop even if cartridge allows winder.
    let mut raw = [0_u8; 78];
    raw[0] = 78;
    raw[3] = 5;
    raw[32] = 1; // TWS = 1
    let winder_media = parse_status("LW-Z5000", &raw).unwrap();
    let drop_stop = EpsonOptions {
        drop_stop: true,
        ..EpsonOptions::default()
    };
    let error = winder_media
        .validate_ready_with_options(24, &drop_stop)
        .unwrap_err();
    assert!(error.to_string().contains("复卷机"), "{error}");
    // Full-cut prohibited cartridge also rejects drop stop.
    raw[32] = 0;
    raw[22] = 0x20;
    let no_cut = parse_status("LW-Z5000", &raw).unwrap();
    assert!(no_cut.validate_ready_with_options(24, &drop_stop).is_err());
}

#[test]
fn thirty_six_mm_tape_with_to_bit_0x80_forbids_half_cut_without_rewriting() {
    for width_code in [6_u8, 0x56] {
        let mut raw = [0_u8; 78];
        raw[0] = 78;
        raw[3] = width_code; // 36 mm
        raw[8] = 0x80; // TO bit 0x80 set
        let status = parse_status("LW-Z5000", &raw).unwrap();
        let constraints = status.media_constraints().unwrap();
        assert!(!constraints.half_cut_allowed);
        assert!(constraints.full_cut_allowed);
        assert!(
            constraints
                .warnings
                .iter()
                .any(|w| w == HALF_CUT_36MM_TO_REASON)
        );
        let half = EpsonOptions {
            half_cut: true,
            ..EpsonOptions::default()
        };
        let error = status.validate_ready_with_options(36, &half).unwrap_err();
        assert_eq!(error.to_string(), HALF_CUT_36MM_TO_REASON);
        // Without half_cut, the existing TO 0x80 unattended-print safety guard still holds.
        let plain = status
            .validate_ready_with_options(36, &EpsonOptions::default())
            .unwrap_err();
        assert!(plain.to_string().contains("确认带宽"));
    }
    // 24 mm with TO 0x80 is NOT the 36 mm half-cut exception; T8O still governs half_cut_allowed.
    let mut narrow = [0_u8; 78];
    narrow[0] = 78;
    narrow[3] = 5;
    narrow[8] = 0x80;
    let status = parse_status("LW-Z5000", &narrow).unwrap();
    assert!(status.media_constraints().unwrap().half_cut_allowed);
}
