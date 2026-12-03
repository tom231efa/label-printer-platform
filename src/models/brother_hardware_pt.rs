//! Additional Brother P-touch hardware series definitions for desktop (`PT-9800PCN`, `PT-D410` /
//! `PT-D460BT` / `PT-D610BT`, `PT-D450` / `PT-D600`) and portable Bluetooth/BLE Cube/Btag models.
//!
//! Parameters come from official Brother software behavior and official specifications.
use super::{
    BatteryFormat, BrotherFamily, Feed, Series, StatusMask, Tubes,
    hardware::{
        H500_TUBES_HS2, MASK_E310BT, MASK_E510, MASK_E550_P710_H500, TZE_180_18_PINS,
        TZE_180_24_PINS,
    },
};

pub(super) const SRC_PT9800: &str = "Brother PT-9800PCN 规格";
pub(super) const SRC_D410: &str = "Brother PT-D410 / D460BT / D610BT 系列规格";
pub(super) const SRC_D450: &str = "Brother PT-D450 / D600 系列规格";
pub(super) const SRC_P300BT: &str = "Brother PT-P300BT 规格";
pub(super) const SRC_P320BT: &str = "Brother PT-P320BT 规格";
pub(super) const SRC_N25BT: &str = "Brother PT-N25BT 规格";

pub(super) const TZE_18: &[u8] = &[4, 6, 9, 12, 18];
pub(super) const TZE_12: &[u8] = &[4, 6, 9, 12];
pub(super) const BTAG_12: &[u8] = &[12];

/// 360 dpi 384-pin print area for PT-9800PCN (3.5–36 mm centered on 384 pins / 48 B per line).
const TZE_9800_360_PINS: &[(u8, u32, u32)] = &[
    (4, 48, 168),
    (6, 64, 160),
    (9, 106, 139),
    (12, 150, 117),
    (18, 234, 75),
    (24, 320, 32),
    (36, 384, 0),
];

/// PT-9800PCN documented 32-byte status error and notification masks (ESC/P Reference v1.03 pp.82–87).
const MASK_PT9800: StatusMask = StatusMask {
    error_1_mask: 0x01 | 0x02 | 0x04 | 0x10 | 0x20 | 0x40,
    error_2_mask: 0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x80,
    extended_errors: &[],
    notifications: &[0x01, 0x02, 0x03, 0x04],
};

/// PT-9800PCN: 384 pins / 48 B per line, 360 dpi head, 3.5–36 mm TZ (laminated / non-laminated)
/// and HG tape (`0x09`), Standard 360×360 / High Resolution 360×720 (HG) / High Speed 360×180 (HG),
/// 200B invalidate, `ESC i c` 5-byte print info, conditional `ESC i A` (1–99), half-cut on
/// laminated/HG tape, TIFF PackBits (`M 02`).
pub static PT9800: Series = Series {
    name: "PT-9800PCN 系列",
    family: BrotherFamily::PtG9800,
    head_dpi: 360,
    line_bytes: 48,
    invalidate_bytes: 200,
    tapes: TZE_9800_360_PINS,
    standard: Feed {
        dpi: 360,
        margin: (14, 1800),
        length: (57, 14_173),
    },
    high_resolution: Some(Feed {
        dpi: 720,
        margin: (28, 3600),
        length: (114, 28_346),
    }),
    high_speed: Some(Feed {
        dpi: 180,
        margin: (7, 900),
        length: (29, 7_086),
    }),
    high_quality: false,
    fine_feed_kind: Some(0x09),
    marks_last_page: false,
    auto_cut: true,
    half_cut: true,
    cut_every_max: 99,
    max_copies: 5000,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_PT9800,
    hg_tape: true,
    fabric_and_satin: false,
    tubes: &[],
    fle: None,
};

/// 180 dpi 128-pin print area for PT-P300BT (3.5–12 mm centered on 128 pins).
const CUBE_128_180_PINS: &[(u8, u32, u32)] = &[(4, 18, 55), (6, 32, 48), (9, 50, 39), (12, 64, 32)];

/// 180 dpi 64-pin print area for PT-P320BT (3.5–12 mm centered on 64 pins).
const CUBE_64_180_PINS: &[(u8, u32, u32)] = &[(4, 18, 23), (6, 32, 16), (9, 50, 7), (12, 64, 0)];

/// 180 dpi 64-pin print area for PT-N25BT (12 mm Btag cassette only).
const BTAG_180_PINS: &[(u8, u32, u32)] = &[(12, 64, 0)];

/// 180 dpi heat-shrink tubes (2:1 only, up to 18 mm slot): PT-D410 / PT-D460BT / PT-D450.
const D410_TUBES_HS2: &[Tubes] = &[Tubes {
    media_type: 0x11,
    ratio: 2,
    sizes: &[
        (6, 5.8, 28, 50),
        (9, 8.8, 48, 40),
        (12, 11.7, 66, 31),
        (18, 17.7, 106, 11),
    ],
    margin: 14,
    length: (31, 3_543),
}];

/// PT-D410 / PT-D460BT: 128 pins, up to 18 mm, 180×180 dpi only, manual cutter (no auto-cut or
/// half-cut), 200B invalidate, `ESC i ! / p / L / C`, TIFF PackBits (`M 02`), HS 2:1 tubes.
pub static D410: Series = Series {
    name: "PT-D410 / D460BT 系列",
    family: BrotherFamily::PtGD410,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 200,
    tapes: TZE_180_18_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_087),
    },
    high_resolution: None,
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: true,
    auto_cut: false,
    half_cut: false,
    cut_every_max: 0,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::E3e5,
    status_mask: MASK_E310BT,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: D410_TUBES_HS2,
    fle: None,
};

/// PT-D610BT: 128 pins, up to 24 mm, 180×180 & 180×360 dpi (`n2=09h`), auto-cut 1–99, no half-cut,
/// 200B invalidate, `ESC i ! / p / L / C`, TIFF PackBits (`M 02`), HS 2:1 tubes.
pub static D610BT: Series = Series {
    name: "PT-D610BT 系列",
    family: BrotherFamily::PtGD410,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 200,
    tapes: TZE_180_24_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_087),
    },
    high_resolution: Some(Feed {
        dpi: 360,
        margin: (28, 1800),
        length: (62, 14_173),
    }),
    high_speed: None,
    high_quality: false,
    fine_feed_kind: Some(0x09),
    marks_last_page: true,
    auto_cut: true,
    half_cut: false,
    cut_every_max: 99,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::E3e5,
    status_mask: MASK_E510,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: H500_TUBES_HS2,
    fle: None,
};

/// PT-D450: 128 pins, up to 18 mm, 180×180 dpi only, manual cutter (omits `ESC i A`), 100B
/// invalidate, legacy command set with TIFF PackBits (`M 02`), HS 2:1 tubes.
pub static D450: Series = Series {
    name: "PT-D450 系列",
    family: BrotherFamily::PtGD450,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 100,
    tapes: TZE_180_18_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_086),
    },
    high_resolution: None,
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: false,
    auto_cut: false,
    half_cut: false,
    cut_every_max: 0,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: D410_TUBES_HS2,
    fle: None,
};

/// PT-D600: 128 pins, up to 24 mm, 180×180 dpi only per official mobile apps, auto-cut 1–99, no
/// half-cut, 100B invalidate, legacy command set with TIFF PackBits (`M 02`), HS 2:1 tubes.
pub static D600: Series = Series {
    name: "PT-D600 系列",
    family: BrotherFamily::PtGD450,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 100,
    tapes: TZE_180_24_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_086),
    },
    high_resolution: None,
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: false,
    auto_cut: true,
    half_cut: false,
    cut_every_max: 99,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: H500_TUBES_HS2,
    fle: None,
};

/// PT-P300BT: 128 pins / 16B/line, 3.5–12 mm TZe / fabric / satin, Classic Bluetooth SPP
/// (insecure RFCOMM), manual cutter (no `ESC i A`), 100B invalidate, TIFF PackBits (`M 02`).
pub static P300BT: Series = Series {
    name: "PT-P300BT 系列",
    family: BrotherFamily::PtBtCube,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 100,
    tapes: CUBE_128_180_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_086),
    },
    high_resolution: None,
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: false,
    auto_cut: false,
    half_cut: false,
    cut_every_max: 0,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: &[],
    fle: None,
};

/// PT-P320BT: 64 pins / 8B/line, 3.5–12 mm TZe / fabric / satin, BLE GATT only, manual cutter
/// (no `ESC i A`), 100B invalidate, `n9=0/1/2`, `ESC i L / C`, raw `M 00` only (no `ESC i ! / p`).
pub static P320BT: Series = Series {
    name: "PT-P320BT 系列",
    family: BrotherFamily::PtBtCube,
    head_dpi: 180,
    line_bytes: 8,
    invalidate_bytes: 100,
    tapes: CUBE_64_180_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_086),
    },
    high_resolution: None,
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: true,
    auto_cut: false,
    half_cut: false,
    cut_every_max: 0,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: &[],
    fle: None,
};

/// PT-N25BT: 64 pins / 8B/line, 12 mm Btag cassette only, `series_code = 0x41` (`model_code = 0x30`),
/// BLE GATT per official Brother app, manual cutter (no `ESC i A`), 100B invalidate, `n9=0/1/2`,
/// `ESC i ! / p / L / C`, raw `M 00` only.
pub static N25BT: Series = Series {
    name: "PT-N25BT 系列",
    family: BrotherFamily::PtBtCube,
    head_dpi: 180,
    line_bytes: 8,
    invalidate_bytes: 100,
    tapes: BTAG_180_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_086),
    },
    high_resolution: None,
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: true,
    auto_cut: false,
    half_cut: false,
    cut_every_max: 0,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: false,
    tubes: &[],
    fle: None,
};
