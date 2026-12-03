//! Shared Brother P-touch hardware series tables, tape/tube print areas, connection presets,
//! and local-agent recognition identifier builders.
//!
//! All values come from the official Brother Raster Command References:
//! - PT-P900 / PT-P900W / PT-P950NW / PT-P910BT Raster Command Reference v1.02
//! - PT-E550W / PT-P750W / PT-P710BT Raster Command Reference v1.02
//! - PT-E310BT / PT-E510 / PT-E560BT Raster Command Reference v1.00
//! - PT-H500 / PT-P700 / PT-E500 Raster Command Reference v1.11
use super::{
    BatteryFormat, BrotherAgentIdentifiers, BrotherBleIdentifier,
    BrotherBluetoothClassicIdentifier, BrotherFamily, BrotherStatusIdentifier,
    BrotherUsbIdentifier, DieCutFlag, Feed, Series, StatusMask, Tubes,
};
use crate::models::Connections;

pub(super) const BROTHER_VID: u16 = 0x04F9;
pub(super) const SERIES_PT: u8 = 0x30;
pub(super) const SERIES_PT_N: u8 = 0x41;
pub(super) const SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";
pub(super) const STATUS_CMD_ESC_I_S: &str = "1B 69 53";
pub(super) const SNMP_RASTER_STATUS_OID: &str = "1.3.6.1.4.1.2435.3.3.9.1.6.1.0";

pub(super) const BLE_PT_PARSER: BrotherBleIdentifier = BrotherBleIdentifier {
    service_uuid: "A76EB9E0-F3AC-4990-84CF-3A94D2426B2B",
    tx_uuid: "A76EB9E2-F3AC-4990-84CF-3A94D2426B2B",
    rx_uuid: "A76EB9E1-F3AC-4990-84CF-3A94D2426B2B",
    write_notify_uuid: Some("A76EB9E3-F3AC-4990-84CF-3A94D2426B2B"),
    notify_uuid: Some("A76EB9E4-F3AC-4990-84CF-3A94D2426B2B"),
    cccd_uuid: Some("00002902-0000-1000-8000-00805F9B34FB"),
    mtu_request: Some(512),
    local_name_pattern: Some("(.*[^_])_?[0-9]{4}$"),
};

pub(super) const SRC_P900: &str = "Brother PT-P900 系列规格";
pub(super) const SRC_D800: &str = "Brother PT-D800W / E800W 系列规格";
pub(super) const SRC_E550: &str = "Brother PT-E550W / P750W 系列规格";
pub(super) const SRC_P910BT: &str = "Brother PT-P910BT 规格";
pub(super) const SRC_E920BT: &str = "Brother PT-E920BT 规格";
pub(super) const SRC_P710BT: &str = "Brother PT-P710BT 规格";
pub(super) const SRC_P715EBT: &str = "Brother PT-P715eBT 规格";
pub(super) const SRC_E720BT: &str = "Brother PT-E720BT 规格";
pub(super) const SRC_E3E5: &str = "Brother PT-E310BT / E510 / E560BT 系列规格";
pub(super) const SRC_P750WC: &str = "Brother PT-P750Wc 规格";
pub(super) const SRC_H500: &str = "Brother PT-H500 / P700 / E500 系列规格";

pub(super) const CONN_LAN_WIFI_USB: Connections = Connections {
    lan: true,
    wifi: true,
    usb: true,
    bluetooth_classic: false,
    ble: false,
};
pub(super) const CONN_LAN_USB: Connections = Connections {
    lan: true,
    wifi: false,
    usb: true,
    bluetooth_classic: false,
    ble: false,
};
pub(super) const CONN_WIFI_USB: Connections = Connections {
    lan: false,
    wifi: true,
    usb: true,
    bluetooth_classic: false,
    ble: false,
};
pub(super) const CONN_USB_ONLY: Connections = Connections {
    lan: false,
    wifi: false,
    usb: true,
    bluetooth_classic: false,
    ble: false,
};
pub(super) const CONN_USB_BT: Connections = Connections {
    lan: false,
    wifi: false,
    usb: true,
    bluetooth_classic: true,
    ble: false,
};
pub(super) const CONN_BT_ONLY: Connections = Connections {
    lan: false,
    wifi: false,
    usb: false,
    bluetooth_classic: true,
    ble: false,
};
pub(super) const CONN_BLE_ONLY: Connections = Connections {
    lan: false,
    wifi: false,
    usb: false,
    bluetooth_classic: false,
    ble: true,
};

// Width 4 stands for 3.5 mm tape as reported in status byte 10.
// On PT-P900, 5/11/21/31 are status width codes for HS 3:1 (5.2/11.2/21.0/31.0 mm) and FLe 21x45 mm.
// On PT-E310BT/E510/E560BT (Raster Reference v1.00 p.34), HS 3:1 11.2 mm and 21.0 mm report 11h (17)
// and 21h (33) respectively.
// On PT-E800T/E800TK/E850TKW, 25..=65 are PVC industrial tube diameter codes (2.5..=6.5 mm).
pub(super) const P900_WIDTHS: &[u8] = &[4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36];
pub(super) const E800T_WIDTHS: &[u8] = &[
    4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36, 25, 30, 35, 40, 50, 60, 65,
];
pub(super) const E920BT_WIDTHS: &[u8] = &[4, 6, 9, 12, 18, 21, 24, 36];
pub(super) const E550_WIDTHS: &[u8] = &[4, 5, 6, 9, 11, 12, 18, 21, 24];
pub(super) const TZE_36: &[u8] = &[4, 6, 9, 12, 18, 24, 36];
pub(super) const TZE_24: &[u8] = &[4, 6, 9, 12, 18, 24];
pub(super) const E310_WIDTHS: &[u8] = &[4, 5, 6, 9, 12, 17, 18];
pub(super) const E510_WIDTHS: &[u8] = &[4, 5, 6, 9, 12, 17, 18, 24, 33];

const TZE_360_PINS: &[(u8, u32, u32)] = &[
    (4, 48, 264),
    (6, 64, 256),
    (9, 106, 235),
    (12, 150, 213),
    (18, 234, 171),
    (24, 320, 128),
    (36, 454, 61),
];

pub(super) const TZE_180_24_PINS: &[(u8, u32, u32)] = &[
    (4, 24, 52),
    (6, 32, 48),
    (9, 50, 39),
    (12, 70, 29),
    (18, 112, 8),
    (24, 128, 0),
];

pub(super) const TZE_180_18_PINS: &[(u8, u32, u32)] = &[
    (4, 24, 52),
    (6, 32, 48),
    (9, 50, 39),
    (12, 70, 29),
    (18, 112, 8),
];

const MASK_P900: StatusMask = StatusMask {
    error_1_mask: 0x01 | 0x02 | 0x04 | 0x08 | 0x40,
    error_2_mask: 0xFF,
    extended_errors: &[0x10, 0x1D, 0x1E, 0x21],
    notifications: &[0x01, 0x02, 0x03, 0x04],
};

const MASK_E800T: StatusMask = StatusMask {
    extended_errors: &[0x10, 0x14, 0x1D, 0x1E, 0x20, 0x21, 0x22],
    ..MASK_P900
};

const MASK_P910BT: StatusMask = StatusMask {
    error_1_mask: 0x01 | 0x04 | 0x08,
    error_2_mask: 0x01 | 0x04 | 0x08 | 0x20 | 0x80,
    extended_errors: &[0x21],
    notifications: &[0x03, 0x04],
};

pub(super) const MASK_E550_P710_H500: StatusMask = StatusMask {
    error_1_mask: 0x01 | 0x04 | 0x08 | 0x40,
    error_2_mask: 0x01 | 0x10 | 0x20,
    extended_errors: &[],
    notifications: &[0x01, 0x02],
};

pub(super) const MASK_E310BT: StatusMask = StatusMask {
    error_1_mask: 0x01 | 0x04 | 0x08 | 0x10 | 0x40,
    error_2_mask: 0x01 | 0x04 | 0x08 | 0x20 | 0x80,
    extended_errors: &[0x21, 0x27],
    notifications: &[0x03, 0x04, 0x0B, 0x0C],
};

pub(super) const MASK_E510: StatusMask = StatusMask {
    error_1_mask: 0x01 | 0x04 | 0x08 | 0x10 | 0x40,
    error_2_mask: 0x01 | 0x04 | 0x08 | 0x10 | 0x20 | 0x80,
    extended_errors: &[0x21, 0x27],
    notifications: &[0x03, 0x04],
};

/// PT-P900 series heat-shrink tubes (2:1 and 3:1), Raster Command Reference v1.02 pp. 14, 18, 21, 26–27, 33.
const P900_TUBES: &[Tubes] = &[
    Tubes {
        media_type: 0x11,
        ratio: 2,
        sizes: &[
            (6, 5.8, 56, 260),
            (9, 8.8, 96, 240),
            (12, 11.7, 132, 222),
            (18, 17.7, 212, 182),
            (24, 23.6, 256, 160),
        ],
        margin: 28,
        length: (60, 7_087),
    },
    Tubes {
        media_type: 0x17,
        ratio: 3,
        sizes: &[
            (5, 5.2, 40, 268),
            (9, 9.0, 88, 244),
            (11, 11.2, 100, 238),
            (21, 21.0, 240, 168),
            (31, 31.0, 360, 108),
        ],
        margin: 28,
        length: (60, 7_087),
    },
];

/// PT-P900 series FLe die-cut flag 21 × 45 mm, Raster Command Reference v1.02 pp. 26–27, 31, 33.
const P900_FLE: DieCutFlag = DieCutFlag {
    media_type: 0x13,
    width_code: 0x15,
    length_mm: 0x2d,
    printable_pins: 254,
    skipped_pins: 160,
    raster_lines: 496,
    margin: 70,
};

/// PT-E310BT heat-shrink tubes (up to 18 mm physical slot), Raster Command Reference v1.00 pp. 24–25, 28, 30, 34.
const E310_TUBES: &[Tubes] = &[
    Tubes {
        media_type: 0x11,
        ratio: 2,
        sizes: &[
            (6, 5.8, 28, 50),
            (9, 8.8, 48, 40),
            (12, 11.7, 66, 31),
            (18, 17.7, 106, 11),
        ],
        margin: 14,
        length: (34, 3_543),
    },
    Tubes {
        media_type: 0x17,
        ratio: 3,
        sizes: &[(5, 5.2, 20, 54), (9, 9.0, 44, 42), (0x11, 11.2, 50, 39)],
        margin: 14,
        length: (34, 3_543),
    },
];

/// PT-E510 / PT-E560BT heat-shrink tubes (up to 24 mm slot), Raster Command Reference v1.00 pp. 24–25, 28, 30, 34.
const E510_TUBES: &[Tubes] = &[
    Tubes {
        media_type: 0x11,
        ratio: 2,
        sizes: &[
            (6, 5.8, 28, 50),
            (9, 8.8, 48, 40),
            (12, 11.7, 66, 31),
            (18, 17.7, 106, 11),
            (24, 23.6, 128, 0),
        ],
        margin: 14,
        length: (34, 3_543),
    },
    Tubes {
        media_type: 0x17,
        ratio: 3,
        sizes: &[
            (5, 5.2, 20, 54),
            (9, 9.0, 44, 42),
            (0x11, 11.2, 50, 39),
            (0x21, 21.0, 120, 4),
        ],
        margin: 14,
        length: (34, 3_543),
    },
];

/// 180 dpi heat-shrink tubes (2:1 only, up to 24 mm slot): PT-P710BT / PT-P715eBT / PT-H500 / PT-D610BT / PT-D600.
pub(super) const H500_TUBES_HS2: &[Tubes] = &[Tubes {
    media_type: 0x11,
    ratio: 2,
    sizes: &[
        (6, 5.8, 28, 50),
        (9, 8.8, 48, 40),
        (12, 11.7, 66, 31),
        (18, 17.7, 106, 11),
        (24, 23.6, 128, 0),
    ],
    margin: 14,
    length: (31, 3_543),
}];

/// 180 dpi heat-shrink tubes (2:1 and 3:1, decimal width codes 5/9/11/21): PT-E550W / PT-P750W / PT-E500 / PT-P700.
const E550_TUBES: &[Tubes] = &[
    Tubes {
        media_type: 0x11,
        ratio: 2,
        sizes: &[
            (6, 5.8, 28, 50),
            (9, 8.8, 48, 40),
            (12, 11.7, 66, 31),
            (18, 17.7, 106, 11),
            (24, 23.6, 128, 0),
        ],
        margin: 14,
        length: (31, 3_543),
    },
    Tubes {
        media_type: 0x17,
        ratio: 3,
        sizes: &[
            (5, 5.2, 20, 54),
            (9, 9.0, 44, 42),
            (11, 11.2, 50, 39),
            (21, 21.0, 120, 4),
        ],
        margin: 14,
        length: (31, 3_543),
    },
];

/// PT-P750Wc heat-shrink tubes (2:1 and 3:1, min length 5.0 mm = 35 dots @ 180 dpi).
const P750WC_TUBES: &[Tubes] = &[
    Tubes {
        media_type: 0x11,
        ratio: 2,
        sizes: &[
            (6, 5.8, 28, 50),
            (9, 8.8, 48, 40),
            (12, 11.7, 66, 31),
            (18, 17.7, 106, 11),
            (24, 23.6, 128, 0),
        ],
        margin: 14,
        length: (35, 3_543),
    },
    Tubes {
        media_type: 0x17,
        ratio: 3,
        sizes: &[
            (5, 5.2, 20, 54),
            (9, 9.0, 44, 42),
            (0x11, 11.2, 50, 39),
            (0x21, 21.0, 120, 4),
        ],
        margin: 14,
        length: (35, 3_543),
    },
];

const P900_VALUES: Series = Series {
    name: "PT-P900 系列",
    family: BrotherFamily::PtGCore,
    head_dpi: 360,
    line_bytes: 70,
    invalidate_bytes: 200,
    tapes: TZE_360_PINS,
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
    high_quality: true,
    fine_feed_kind: Some(0x09),
    marks_last_page: true,
    auto_cut: true,
    half_cut: true,
    cut_every_max: 99,
    max_copies: 5000,
    reports_power: true,
    battery_format: BatteryFormat::P900AcCode4,
    status_mask: MASK_P900,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: P900_TUBES,
    fle: Some(P900_FLE),
};

/// PT-P900 / P900W / P950NW, Raster Command Reference v1.02: 560 pins (p.20), feed limits (pp.17–18),
/// commands (pp.33–40), status (pp.24–31). Cut interval capped at 99 to match official software.
pub static P900: Series = P900_VALUES;

/// PT-D800W / E800W. Share the PT-P900 560-pin head, HS 2:1/3:1 tubes, FLe flag,
/// and fabric/satin media confirmed by official Brother apps; no print-quality priority or PVC tube.
pub static D800: Series = Series {
    name: "PT-D800W / E800W 系列",
    high_quality: false,
    ..P900_VALUES
};

/// PT-E800T / E800TK / E850TKW. Share the 560-pin head, HS 2:1/3:1 tubes, FLe 21 × 45 mm flag,
/// fabric/satin/flexible media, plus the dedicated 144-pin PVC tube head; no print-quality priority.
pub static E800T: Series = Series {
    name: "PT-E800T / E800TK / E850TKW 系列",
    high_quality: false,
    status_mask: MASK_E800T,
    ..P900_VALUES
};

/// PT-E550W / P750W, Raster Command Reference v1.02: 128 pins (p.20), feed limits (pp.17–18),
/// commands (pp.31–37), status (pp.24–27); uses TIFF PackBits (`M 02`), fabric/satin, and HS
/// 2:1/3:1 tubes per official Brother apps.
pub static E550: Series = Series {
    name: "PT-E550W / P750W 系列",
    family: BrotherFamily::PtGE550,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 100,
    tapes: TZE_180_24_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_086),
    },
    high_resolution: Some(Feed {
        dpi: 360,
        margin: (28, 1800),
        length: (60, 14_172),
    }),
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: false,
    auto_cut: true,
    half_cut: true,
    cut_every_max: 99,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: E550_TUBES,
    fle: None,
};

/// PT-P910BT, Raster Command Reference v1.02: 560 pins, 360×360 dpi only, explicit `ESC i !`,
/// no high-resolution/draft/quality modes, no heat-shrink tube or FLe support (pp.9, 22, 29–31, 40, 45).
pub static P910BT: Series = Series {
    name: "PT-P910BT 系列",
    family: BrotherFamily::PtGP910bt,
    head_dpi: 360,
    line_bytes: 70,
    invalidate_bytes: 200,
    tapes: TZE_360_PINS,
    standard: Feed {
        dpi: 360,
        margin: (14, 1800),
        length: (57, 14_173),
    },
    high_resolution: None,
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: true,
    auto_cut: true,
    half_cut: true,
    cut_every_max: 99,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::P910bt,
    status_mask: MASK_P910BT,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: &[],
    fle: None,
};

/// PT-E920BT: shares the PT-P910BT 560-pin 360×360 dpi protocol plus FLe 21 × 45 mm die-cut
/// flags confirmed by official Brother apps.
pub static E920BT: Series = Series {
    name: "PT-E920BT 系列",
    fle: Some(P900_FLE),
    ..P910BT
};

/// PT-P710BT / PT-P715eBT, Raster Command Reference v1.02 and official Brother specs:
/// 128 pins, 180×180 & 180×360 dpi, explicit `ESC i !`, omits `ESC i A` (cut every 1 label only),
/// disables half-cut, supports fabric/flexible/satin and HS 2:1.
pub static P710BT: Series = Series {
    name: "PT-P710BT 系列",
    family: BrotherFamily::PtGP710bt,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 100,
    tapes: TZE_180_24_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (31, 7_086),
    },
    high_resolution: Some(Feed {
        dpi: 360,
        margin: (28, 1800),
        length: (60, 14_172),
    }),
    high_speed: None,
    high_quality: false,
    fine_feed_kind: None,
    marks_last_page: false,
    auto_cut: true,
    half_cut: false,
    cut_every_max: 1,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: H500_TUBES_HS2,
    fle: None,
};

/// PT-E720BT: shares the PT-P710BT 128-pin 180/360 dpi protocol without heat-shrink tubes.
pub static E720BT: Series = Series {
    name: "PT-E720BT 系列",
    tubes: &[],
    ..P710BT
};

/// PT-E310BT, Raster Command Reference v1.00: 128 pins, 18 mm max slot, 180×180 dpi only, manual
/// cutter (no auto-cut or half-cut), 200B invalidate, `ESC i !` / `ESC i p` / `ESC i L` / `ESC i C`
/// (pp.10–11, 24–25, 28, 34, 42–48).
pub static E310BT: Series = Series {
    name: "PT-E310BT 系列",
    family: BrotherFamily::PtGE3e5,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 200,
    tapes: TZE_180_18_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (34, 7_087),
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
    tubes: E310_TUBES,
    fle: None,
};

/// PT-E510 / PT-E560BT, Raster Command Reference v1.00: 128 pins, up to 24 mm, 180×180 & 180×360
/// dpi (`n2=09h` for high-resolution laminated tape), auto-cut every N (1–99), half-cut, 200B
/// invalidate, `ESC i !` / `ESC i p` / `ESC i L` / `ESC i C` (pp.10–11, 24–25, 28, 34, 42–48).
pub static E510: Series = Series {
    name: "PT-E510 / E560BT 系列",
    family: BrotherFamily::PtGE3e5,
    head_dpi: 180,
    line_bytes: 16,
    invalidate_bytes: 200,
    tapes: TZE_180_24_PINS,
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (34, 7_087),
    },
    high_resolution: Some(Feed {
        dpi: 360,
        margin: (28, 1800),
        length: (68, 14_173),
    }),
    high_speed: None,
    high_quality: false,
    fine_feed_kind: Some(0x09),
    marks_last_page: true,
    auto_cut: true,
    half_cut: true,
    cut_every_max: 99,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::E3e5,
    status_mask: MASK_E510,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: E510_TUBES,
    fle: None,
};

/// PT-P750Wc: shares the `pt-G-e3e5` command set (`ESC i ! / p / L / C`, `n9=0/1/2`, high-res
/// `n2=09h`, auto-cut 1–99, half-cut, HS 2:1/3:1) with 5.0 mm minimum label length (35/70 dots).
pub static P750WC: Series = Series {
    name: "PT-P750Wc 系列",
    standard: Feed {
        dpi: 180,
        margin: (14, 900),
        length: (35, 7_087),
    },
    high_resolution: Some(Feed {
        dpi: 360,
        margin: (28, 1800),
        length: (70, 14_173),
    }),
    tubes: P750WC_TUBES,
    ..E510
};

/// PT-H500, Raster Command Reference v1.11 and official Brother specs: 128 pins,
/// 180×180 dpi only, 100B invalidate, omits `ESC i A` and `ESC i !`, lowercase `g` (`67h`),
/// supports fabric/satin and HS 2:1 tubes only.
pub static H500: Series = Series {
    name: "PT-H500 / P700 / E500 系列",
    family: BrotherFamily::PtGH500,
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
    cut_every_max: 1,
    max_copies: 200,
    reports_power: false,
    battery_format: BatteryFormat::None,
    status_mask: MASK_E550_P710_H500,
    hg_tape: false,
    fabric_and_satin: true,
    tubes: H500_TUBES_HS2,
    fle: None,
};

/// PT-E500 / PT-P700: shares `pt-g-h500` wire format with both HS 2:1 and HS 3:1 tube support.
pub static E500: Series = Series {
    tubes: E550_TUBES,
    ..H500
};

pub(super) const fn with_editor_lite_pids(
    mut id: BrotherAgentIdentifiers,
    editor_lite_pids: &'static [u16],
) -> BrotherAgentIdentifiers {
    if let Some(mut usb) = id.usb {
        usb.editor_lite_pids = editor_lite_pids;
        id.usb = Some(usb);
    }
    id
}

pub(super) const fn id_net_usb(
    model_code: u8,
    pids: &'static [u16],
    device_id_model: Option<&'static str>,
    pid_conflict_note: Option<&'static str>,
) -> BrotherAgentIdentifiers {
    BrotherAgentIdentifiers {
        usb: Some(BrotherUsbIdentifier {
            vid: BROTHER_VID,
            pids,
            editor_lite_pids: &[],
            device_id_model,
            pid_conflict_note,
        }),
        status: BrotherStatusIdentifier {
            series_code: SERIES_PT,
            model_code,
        },
        bluetooth_classic: None,
        ble: None,
        snmp_status_oid: Some(SNMP_RASTER_STATUS_OID),
        wifi_direct: None,
    }
}

pub(super) const fn id_usb_only(
    model_code: u8,
    pids: &'static [u16],
    pid_conflict_note: Option<&'static str>,
) -> BrotherAgentIdentifiers {
    BrotherAgentIdentifiers {
        usb: Some(BrotherUsbIdentifier {
            vid: BROTHER_VID,
            pids,
            editor_lite_pids: &[],
            device_id_model: None,
            pid_conflict_note,
        }),
        status: BrotherStatusIdentifier {
            series_code: SERIES_PT,
            model_code,
        },
        bluetooth_classic: None,
        ble: None,
        snmp_status_oid: None,
        wifi_direct: None,
    }
}

pub(super) const fn id_usb_bt(
    model_code: u8,
    pids: &'static [u16],
    insecure_rfcomm: bool,
    pid_conflict_note: Option<&'static str>,
) -> BrotherAgentIdentifiers {
    BrotherAgentIdentifiers {
        usb: Some(BrotherUsbIdentifier {
            vid: BROTHER_VID,
            pids,
            editor_lite_pids: &[],
            device_id_model: None,
            pid_conflict_note,
        }),
        status: BrotherStatusIdentifier {
            series_code: SERIES_PT,
            model_code,
        },
        bluetooth_classic: Some(BrotherBluetoothClassicIdentifier {
            spp_uuid: SPP_UUID,
            insecure_rfcomm,
            name_filters: &[],
            status_command: STATUS_CMD_ESC_I_S,
        }),
        ble: None,
        snmp_status_oid: None,
        wifi_direct: None,
    }
}

pub(super) const fn id_bt_only(
    series_code: u8,
    model_code: u8,
    insecure_rfcomm: bool,
) -> BrotherAgentIdentifiers {
    BrotherAgentIdentifiers {
        usb: None,
        status: BrotherStatusIdentifier {
            series_code,
            model_code,
        },
        bluetooth_classic: Some(BrotherBluetoothClassicIdentifier {
            spp_uuid: SPP_UUID,
            insecure_rfcomm,
            name_filters: &[],
            status_command: STATUS_CMD_ESC_I_S,
        }),
        ble: None,
        snmp_status_oid: None,
        wifi_direct: None,
    }
}

pub(super) const fn id_ble_only(series_code: u8, model_code: u8) -> BrotherAgentIdentifiers {
    BrotherAgentIdentifiers {
        usb: None,
        status: BrotherStatusIdentifier {
            series_code,
            model_code,
        },
        bluetooth_classic: None,
        ble: Some(BLE_PT_PARSER),
        snmp_status_oid: None,
        wifi_direct: None,
    }
}
