//! Model catalog and protocol capability profiles for Brother QL series (`ql-g`).
//!
//! Covers all 12 confirmed `ql-g` models (`QL-580N`, `QL-600`, `QL-700`, `QL-710W`, `QL-720NW`,
//! `QL-800`, `QL-810W`, `QL-820NWB`, `QL-1060N`, `QL-1100`, `QL-1110NWB`, `QL-1115NWB`) and their
//! 4 confirmed regional aliases (`QL-810Wc`, `QL-820NWBc`, `QL-1100c`, `QL-1110NWBc`).
//! Next-generation QL models (`QL-2010` / `2110` / `2140NW` / `2150NWB` / `4110` / `4150NWB`) use
//! a separate protocol (`ql2-bson`) and are handled in `brother_ql2`.
//!
//! All values come directly from Brother official references:
//! - Raster Command Reference: QL-500/550/560/570/580N/650TD/700/1050/1060N
//! - Raster Command Reference: QL-600 / QL-710W / QL-720NW v1.02
//! - Raster Command Reference: QL-800 / QL-810W / QL-820NWB v1.01
//! - Raster Command Reference: QL-1100 / QL-1110NWB / QL-1115NWB v1.00
//! - Brother Mobile SDK v4.6.1 Release Notes (regional `c` aliases)
use crate::models::{
    AgentIdentifiers, BluetoothClassicIdentifier, Connections, UsbIdentifier, WifiDirectIdentifier,
    WifiDirectPasswordPolicy, WifiDirectProtocol,
};
use serde::Serialize;

#[path = "brother_ql_models_legacy.rs"]
mod legacy;

pub use legacy::{QL_580N, QL_700, QL_710W, QL_720NW, QL_1060N};

/// Status frame byte 3 identifying the QL series (`'4'`, `0x34`).
pub const QL_SERIES_CODE: u8 = 0x34;
/// Official Brother USB Vendor ID.
pub const BROTHER_USB_VID: u16 = 0x04F9;
/// Raw TCP print port for networked QL models.
pub const QL_TCP_PORT: u16 = 9100;
/// Standard Bluetooth Classic Serial Port Profile (SPP / RFCOMM) UUID.
pub const BROTHER_BT_SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";
/// Brother SNMP status OID returning the same 32-byte block as `ESC i S`.
pub const BROTHER_SNMP_STATUS_OID: [u32; 14] = [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 6, 1, 0];

pub(super) const SRC_QL600: &str =
    "Brother QL-600 / QL-710W / QL-720NW Raster Command Reference v1.02";
const SRC_QL800: &str = "Brother QL-800 / QL-810W / QL-820NWB Raster Command Reference v1.01";
const SRC_QL1100: &str = "Brother QL-1100 / QL-1110NWB / QL-1115NWB Raster Command Reference v1.00";
const SRC_ALIASES: &str = "Brother Mobile SDK v4.6.1 Release Notes";

const BT_CLASSIC_QL: BluetoothClassicIdentifier = BluetoothClassicIdentifier {
    spp_uuid: BROTHER_BT_SPP_UUID,
    // Official references do not specify Bluetooth advertised name filters for QL models.
    name_filters: &[],
    status_command: "1B 69 53",
};

/// Feed-direction resolution and documented continuous-tape dot limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct QlFeedLimits {
    /// Resolution along the feed direction in dots per inch (300 or 600).
    pub feed_dpi: u32,
    /// Smallest and largest feed margin on each end of a continuous label, in dots.
    pub margin_dots: (u16, u16),
    /// Shortest and longest continuous label length, in dots at `feed_dpi`.
    pub length_dots: (u32, u32),
}

/// Confirmed per-model print option capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct QlOptionCapabilities {
    /// `ESC i M` bit 6 (`0x40`).
    pub auto_cut: bool,
    /// Maximum interval for `ESC i A` (official editor caps at 99; wire command accepts 1..=255).
    pub cut_every_max: u8,
    /// `ESC i K` bit 3 (`0x08`, default enabled).
    pub cut_at_end: bool,
    /// `ESC i K` bit 0 (`0x01`) + two-color raster `w 01/02` (QL-8xx with 62 mm DK-2251 only).
    pub two_color_black_red: bool,
    /// `ESC i K` bit 6 (`0x40`, 300×600 dpi monochrome only; conservatively closed on QL-11xx).
    pub high_resolution_600: bool,
    /// `ESC i z` valid flag `0x40` (monochrome only; invalid in two-color mode).
    pub print_quality_priority: bool,
    /// Mirroring is performed by horizontally flipping raster columns in software, not `ESC i M`.
    pub software_mirror: bool,
    /// Half-cut is not supported on QL models.
    pub half_cut: bool,
    /// Chain printing is not supported on QL models.
    pub chain_print: bool,
    /// Special-tape no-cut mode is not supported on QL models.
    pub special_tape_no_cut: bool,
}

/// Per-model wire-protocol parameters driving the encoder and status decoder without name branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct QlProtocolCapabilities {
    /// Leading `0x00` invalidate byte count sent before `ESC @` at job start.
    pub invalidate_bytes: usize,
    /// Whether `ESC i a 01` dynamic command-mode switch is supported (`false` on raster-only QL-700).
    pub supports_command_mode_switch: bool,
    /// Whether `M` (`0x4D 0x00|0x02`) compression selection is supported (`false` on QL-600/700/800).
    pub supports_compression: bool,
    /// Whether `Z` (`0x5A`) zero-raster line is supported in TIFF mode (`false` on QL-600/700/800).
    pub supports_zero_raster: bool,
    /// Whether `ESC i !` (`1B 69 21 n`) is supported (`false` on QL-580N/600/700/710W/720NW/1060N).
    pub supports_auto_status_notify_cmd: bool,
    /// Factory default of `ESC i !`: `Some(true)` = Notify (`0x00`), `None` when unsupported.
    pub auto_status_notify_default: Option<bool>,
    /// Default command mode on power-up (`0x01` Raster on QL-600/700; `0x00` ESC/P on others).
    pub default_command_mode: u8,
    /// Whether `ESC i a FF` must be appended after `0x1A` at job end (`true` on QL-600).
    pub reset_mode_at_job_end: bool,
    /// Documented value of status frame byte 6 (`0x30` on QL-600/710W/720NW/8xx; `0x00` on others).
    pub status_byte6_reserved: u8,
    /// Documented value of status frame byte 14 (`Some(0x3F)` on QL-600/710W/720NW/8xx; `None` on others).
    pub status_byte14_sensor: Option<u8>,
    /// Bitmask of documented error bits in status frame byte 8 (`error_1`).
    pub status_error1_mask: u8,
    /// Bitmask of documented error bits in status frame byte 9 (`error_2`).
    pub status_error2_mask: u8,
    /// Wire/status length byte for 60×86 mm die-cut labels (`87` on QL-580N/600/7xx/1060N/11xx; `86` on QL-8xx).
    pub media_60x86_length_code: u8,
    /// Required `ESC i d` margin in 300 dpi dots for 12 mm round labels (`35` on QL-580N/700; `0` on others).
    pub die_cut_12dia_margin_dots: u16,
}

/// Additional QL transport metadata not represented by `crate::models::AgentIdentifiers`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct QlTransportMeta {
    /// Raw TCP print port (`Some(9100)` when LAN or Wi-Fi is present; `None` for USB-only models).
    pub tcp_port: Option<u16>,
    /// Read-only SNMP status OID (`Some` when LAN or Wi-Fi is present).
    pub snmp_status_oid: Option<&'static [u32]>,
    /// Whether the USB interface also enumerates as Mass Storage (Editor Lite) per Appendix A.
    pub usb_mass_storage_editor_lite: bool,
    /// Verified USB Product IDs reported when the printer enumerates in Editor Lite Mass Storage mode.
    pub editor_lite_pids: &'static [u16],
    /// Whether Wireless Direct is confirmed (`None` when not individually verified).
    pub wireless_direct: Option<bool>,
}

/// Media-table subset flags for a QL model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct QlMediaSupport {
    /// Maximum supported DK roll width in millimetres.
    pub max_width_mm: f64,
    /// Supports 54×29 mm die-cut label (QL-800/810W/820NWB Raster Reference v1.01 pp.15, 20, 25).
    pub supports_54x29_die_cut: bool,
    /// Supports 102 mm wide DK rolls (QL-1100/1110NWB/1115NWB).
    pub supports_102mm_media: bool,
    /// Supports 103 mm / 103×164 mm wide DK rolls (`false` on QL-1115NWB per v1.00 pp.14, 16, 19–20).
    pub supports_103mm_media: bool,
}

/// Confirmed regional alias mapped to its base `ql-g` model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct QlAlias {
    pub alias: &'static str,
    pub base_model: &'static str,
    pub source: &'static str,
}

/// Complete specification of one Brother QL (`ql-g`) printer model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct QlModel {
    pub name: &'static str,
    pub display_name: &'static str,
    pub aliases: &'static [&'static str],
    pub series_code: u8,
    pub model_code: u8,
    /// Total physical print-head pins across the roll (720 or 1296).
    pub head_pins: u32,
    /// Bytes per uncompressed monochrome raster line (`head_pins / 8`: 90 or 162).
    pub line_bytes: usize,
    /// Print-head resolution across the roll in DPI (always 300).
    pub head_dpi: u32,
    /// Standard 300×300 dpi feed geometry and continuous-length limits.
    pub standard_feed: QlFeedLimits,
    /// Optional 300×600 dpi high-resolution feed geometry (monochrome only; `None` on QL-11xx).
    pub high_res_feed: Option<QlFeedLimits>,
    /// Official editor maximum copies per job (platform safety ceiling may be lower).
    pub max_copies: u16,
    pub connections: Connections,
    pub agent_identifiers: AgentIdentifiers,
    pub transport: QlTransportMeta,
    pub options: QlOptionCapabilities,
    pub protocol: QlProtocolCapabilities,
    pub media_support: QlMediaSupport,
    pub source: &'static str,
}

impl QlModel {
    /// Whether this model has a wired LAN or Wi-Fi interface reachable over TCP 9100 + SNMP.
    pub const fn is_networked(&self) -> bool {
        self.connections.has_network()
    }

    /// Documented error bitmask for `error_1` (byte 8) or `error_2` (byte 9).
    pub const fn error_mask(&self, field: &str) -> u8 {
        if field.len() == 7 && field.as_bytes()[6] == b'1' {
            self.protocol.status_error1_mask
        } else {
            self.protocol.status_error2_mask
        }
    }
}

pub(super) const FEED_720_STANDARD: QlFeedLimits = QlFeedLimits {
    feed_dpi: 300,
    margin_dots: (35, 1_500),
    length_dots: (150, 11_811),
};

// Raster Command Reference QL-600 v1.02 pp.12, 15–16 and QL-800 v1.01 pp.13, 16–17 specify
// 600 dpi in the paper length direction (2:1 proportion) with dots scaled from the 300 dpi tables.
pub(super) const FEED_720_HIGH_RES: QlFeedLimits = QlFeedLimits {
    feed_dpi: 600,
    margin_dots: (70, 3_000),
    length_dots: (300, 23_622),
};

const FEED_1296_STANDARD: QlFeedLimits = QlFeedLimits {
    feed_dpi: 300,
    margin_dots: (35, 1_500),
    length_dots: (301, 35_434),
};

// Error bitmasks from official status tables:
// - QL-600 / QL-710W / QL-720NW (v1.02 p.23) & QL-8xx (v1.01 p.24):
//   error_1 bits 0,1,2,4,5 = 0x37; error_2 bits 0,1,2,4,6,7 = 0xD7.
// - QL-11xx (v1.00 p.24):
//   error_1 bits 0,2,5 = 0x25 (bits 1 & 4 are "(Not used)"); error_2 bits 0,1,2,4,6,7 = 0xD7.
pub(super) const ERR1_MASK_QL600_8XX: u8 = 0x01 | 0x02 | 0x04 | 0x10 | 0x20;
const ERR1_MASK_QL11XX: u8 = 0x01 | 0x04 | 0x20;
pub(super) const ERR2_MASK_ALL_QL: u8 = 0x01 | 0x02 | 0x04 | 0x10 | 0x40 | 0x80;

pub(super) const OPTS_QL600: QlOptionCapabilities = QlOptionCapabilities {
    auto_cut: true,
    cut_every_max: 99,
    cut_at_end: true,
    two_color_black_red: false,
    high_resolution_600: true,
    print_quality_priority: true,
    software_mirror: true,
    half_cut: false,
    chain_print: false,
    special_tape_no_cut: false,
};

const OPTS_QL8XX: QlOptionCapabilities = QlOptionCapabilities {
    two_color_black_red: true,
    ..OPTS_QL600
};

// QL-1100 / QL-1110NWB / QL-1115NWB Raster Command Reference v1.00 p.13 lists 300×300 dpi only
// (contradicting ESC i K bit 6 on p.36); 300×600 high-resolution mode is conservatively closed.
pub(super) const OPTS_QL11XX: QlOptionCapabilities = QlOptionCapabilities {
    two_color_black_red: false,
    high_resolution_600: false,
    ..OPTS_QL600
};

const QL_DIRECT_PREFIXES: &[&str] = &["DIRECT-"];

const fn wifi_direct_ql(
    ssid_model_tokens: &'static [&'static str],
    password_prefix: &'static str,
) -> WifiDirectIdentifier {
    WifiDirectIdentifier {
        protocol: WifiDirectProtocol::BrotherSnmpTcp9100,
        ssid_prefixes: QL_DIRECT_PREFIXES,
        ssid_model_tokens,
        default_password_policy: WifiDirectPasswordPolicy::BrotherPrefixSerial5Once,
        default_password_hint: Some(password_prefix),
        fallback_ip: None,
        tcp_port: QL_TCP_PORT,
    }
}

pub(super) const fn usb_id(pid: u16) -> UsbIdentifier {
    UsbIdentifier {
        vid: BROTHER_USB_VID,
        pid,
        // IEEE-1284 GET_DEVICE_ID model strings are not listed in the QL Raster References.
        device_id_model: "",
        hardware_id: None,
    }
}

pub const ALIASES: &[QlAlias] = &[
    QlAlias {
        alias: "QL-810Wc",
        base_model: "QL-810W",
        source: SRC_ALIASES,
    },
    QlAlias {
        alias: "QL-820NWBc",
        base_model: "QL-820NWB",
        source: SRC_ALIASES,
    },
    QlAlias {
        alias: "QL-1100c",
        base_model: "QL-1100",
        source: SRC_ALIASES,
    },
    QlAlias {
        alias: "QL-1110NWBc",
        base_model: "QL-1110NWB",
        source: SRC_ALIASES,
    },
];

pub static QL_600: QlModel = QlModel {
    name: "QL-600",
    display_name: "Brother QL-600",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x47,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: Some(FEED_720_HIGH_RES),
    max_copies: 9_999,
    connections: Connections {
        lan: false,
        wifi: false,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x20C0)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: None,
        snmp_status_oid: None,
        usb_mass_storage_editor_lite: false,
        editor_lite_pids: &[],
        wireless_direct: Some(false),
    },
    options: OPTS_QL600,
    protocol: QlProtocolCapabilities {
        invalidate_bytes: 200,
        supports_command_mode_switch: true,
        supports_compression: false,
        supports_zero_raster: false,
        supports_auto_status_notify_cmd: false,
        auto_status_notify_default: None,
        default_command_mode: 0x01,
        reset_mode_at_job_end: true,
        status_byte6_reserved: 0x30,
        status_byte14_sensor: Some(0x3F),
        status_error1_mask: ERR1_MASK_QL600_8XX,
        status_error2_mask: ERR2_MASK_ALL_QL,
        media_60x86_length_code: 87,
        die_cut_12dia_margin_dots: 0,
    },
    media_support: QlMediaSupport {
        max_width_mm: 62.0,
        supports_54x29_die_cut: false,
        supports_102mm_media: false,
        supports_103mm_media: false,
    },
    source: SRC_QL600,
};

pub static QL_800: QlModel = QlModel {
    name: "QL-800",
    display_name: "Brother QL-800",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x38,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: Some(FEED_720_HIGH_RES),
    max_copies: 9_999,
    connections: Connections {
        lan: false,
        wifi: false,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x209B)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: None,
        snmp_status_oid: None,
        usb_mass_storage_editor_lite: true,
        editor_lite_pids: &[0x209E],
        wireless_direct: Some(false),
    },
    options: OPTS_QL8XX,
    protocol: QlProtocolCapabilities {
        invalidate_bytes: 400,
        supports_command_mode_switch: true,
        supports_compression: false,
        supports_zero_raster: false,
        supports_auto_status_notify_cmd: true,
        auto_status_notify_default: Some(true),
        default_command_mode: 0x00,
        reset_mode_at_job_end: false,
        status_byte6_reserved: 0x30,
        status_byte14_sensor: Some(0x3F),
        status_error1_mask: ERR1_MASK_QL600_8XX,
        status_error2_mask: ERR2_MASK_ALL_QL,
        media_60x86_length_code: 86,
        die_cut_12dia_margin_dots: 0,
    },
    media_support: QlMediaSupport {
        max_width_mm: 62.0,
        supports_54x29_die_cut: true,
        supports_102mm_media: false,
        supports_103mm_media: false,
    },
    source: SRC_QL800,
};

pub static QL_810W: QlModel = QlModel {
    name: "QL-810W",
    display_name: "Brother QL-810W",
    aliases: &["QL-810Wc"],
    series_code: QL_SERIES_CODE,
    model_code: 0x39,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: Some(FEED_720_HIGH_RES),
    max_copies: 9_999,
    connections: Connections {
        lan: false,
        wifi: true,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x209C)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: Some(wifi_direct_ql(&["QL-810W"], "810")),
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: true,
        editor_lite_pids: &[0x209F],
        wireless_direct: Some(true),
    },
    options: OPTS_QL8XX,
    protocol: QlProtocolCapabilities {
        supports_compression: true,
        supports_zero_raster: true,
        ..QL_800.protocol
    },
    media_support: QL_800.media_support,
    source: SRC_QL800,
};

pub static QL_820NWB: QlModel = QlModel {
    name: "QL-820NWB",
    display_name: "Brother QL-820NWB",
    aliases: &["QL-820NWBc"],
    series_code: QL_SERIES_CODE,
    model_code: 0x41,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: Some(FEED_720_HIGH_RES),
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: true,
        usb: true,
        bluetooth_classic: true,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x209D)),
        bluetooth_classic: Some(BT_CLASSIC_QL),
        ble: None,
        mdns_service: None,
        wifi_direct: Some(wifi_direct_ql(&["QL-820NWB"], "820")),
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: true,
        editor_lite_pids: &[],
        wireless_direct: Some(true),
    },
    options: OPTS_QL8XX,
    protocol: QL_810W.protocol,
    media_support: QL_800.media_support,
    source: SRC_QL800,
};

pub static QL_1100: QlModel = QlModel {
    name: "QL-1100",
    display_name: "Brother QL-1100",
    aliases: &["QL-1100c"],
    series_code: QL_SERIES_CODE,
    model_code: 0x43,
    head_pins: 1_296,
    line_bytes: 162,
    head_dpi: 300,
    standard_feed: FEED_1296_STANDARD,
    high_res_feed: None,
    max_copies: 9_999,
    connections: Connections {
        lan: false,
        wifi: false,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x20A7)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: None,
        snmp_status_oid: None,
        usb_mass_storage_editor_lite: true,
        editor_lite_pids: &[0x20A9],
        wireless_direct: Some(false),
    },
    options: OPTS_QL11XX,
    protocol: QlProtocolCapabilities {
        invalidate_bytes: 350,
        supports_command_mode_switch: true,
        supports_compression: true,
        supports_zero_raster: true,
        supports_auto_status_notify_cmd: true,
        auto_status_notify_default: Some(true),
        default_command_mode: 0x00,
        reset_mode_at_job_end: false,
        status_byte6_reserved: 0x00,
        status_byte14_sensor: None,
        status_error1_mask: ERR1_MASK_QL11XX,
        status_error2_mask: ERR2_MASK_ALL_QL,
        media_60x86_length_code: 87,
        die_cut_12dia_margin_dots: 0,
    },
    media_support: QlMediaSupport {
        max_width_mm: 103.6,
        supports_54x29_die_cut: false,
        supports_102mm_media: true,
        supports_103mm_media: true,
    },
    source: SRC_QL1100,
};

pub static QL_1110NWB: QlModel = QlModel {
    name: "QL-1110NWB",
    display_name: "Brother QL-1110NWB",
    aliases: &["QL-1110NWBc"],
    series_code: QL_SERIES_CODE,
    model_code: 0x44,
    head_pins: 1_296,
    line_bytes: 162,
    head_dpi: 300,
    standard_feed: FEED_1296_STANDARD,
    high_res_feed: None,
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: true,
        usb: true,
        bluetooth_classic: true,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x20A8)),
        bluetooth_classic: Some(BT_CLASSIC_QL),
        ble: None,
        mdns_service: None,
        wifi_direct: Some(wifi_direct_ql(&["QL-1110NWB"], "111")),
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: false,
        editor_lite_pids: &[],
        wireless_direct: Some(true),
    },
    options: OPTS_QL11XX,
    protocol: QL_1100.protocol,
    media_support: QL_1100.media_support,
    source: SRC_QL1100,
};

pub static QL_1115NWB: QlModel = QlModel {
    name: "QL-1115NWB",
    display_name: "Brother QL-1115NWB",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x45,
    head_pins: 1_296,
    line_bytes: 162,
    head_dpi: 300,
    standard_feed: FEED_1296_STANDARD,
    high_res_feed: None,
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: true,
        usb: true,
        bluetooth_classic: true,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x20AB)),
        bluetooth_classic: Some(BT_CLASSIC_QL),
        ble: None,
        mdns_service: None,
        wifi_direct: Some(wifi_direct_ql(&["QL-1115NWB"], "111")),
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: false,
        editor_lite_pids: &[],
        wireless_direct: Some(true),
    },
    options: OPTS_QL11XX,
    protocol: QL_1100.protocol,
    media_support: QlMediaSupport {
        max_width_mm: 101.6,
        supports_54x29_die_cut: false,
        supports_102mm_media: true,
        supports_103mm_media: false,
    },
    source: SRC_QL1100,
};

/// All 12 confirmed `ql-g` models.
pub const MODELS: &[&QlModel] = &[
    &QL_580N,
    &QL_600,
    &QL_700,
    &QL_710W,
    &QL_720NW,
    &QL_800,
    &QL_810W,
    &QL_820NWB,
    &QL_1060N,
    &QL_1100,
    &QL_1110NWB,
    &QL_1115NWB,
];

fn strip_brother_prefix(name: &str) -> &str {
    let trimmed = name.trim();
    trimmed
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("Brother"))
        .map_or(trimmed, |_| trimmed[7..].trim_start())
}

/// Finds a `ql-g` model by canonical name or confirmed regional alias, with optional `"Brother "`
/// prefix (case-insensitive).
pub fn find_by_name(name: &str) -> Option<&'static QlModel> {
    let candidate = strip_brother_prefix(name);
    MODELS.iter().copied().find(|model| {
        model.name.eq_ignore_ascii_case(candidate)
            || model
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(candidate))
    })
}

/// Finds a `ql-g` model by its status frame series code (byte 3) and model code (byte 4).
pub fn find_by_code(series_code: u8, model_code: u8) -> Option<&'static QlModel> {
    MODELS
        .iter()
        .copied()
        .find(|model| model.series_code == series_code && model.model_code == model_code)
}

/// Finds a `ql-g` model by USB Vendor ID and Product ID.
pub fn find_by_usb_pid(vid: u16, pid: u16) -> Option<&'static QlModel> {
    MODELS.iter().copied().find(|model| {
        model
            .agent_identifiers
            .usb
            .is_some_and(|usb| usb.vid == vid && usb.pid == pid)
    })
}
