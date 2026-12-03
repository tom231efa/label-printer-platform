//! Model catalog and protocol capability profiles for Brother next-generation QL2 (`ql2-bson`)
//! label printers: `QL-2010`, `QL-2110`, `QL-2140NW`, `QL-2150NWB`, `QL-4110`, and `QL-4150NWB`.
//!
//! All hardware geometry, USB/Bluetooth/network identifiers, cutter/option capabilities, and
//! wire-protocol parameters follow confirmed official application behavior for the QL2 series
//! (series code `0x44`, protocol version `107`, left-aligned print head).
use crate::models::{
    BrotherAgentIdentifiers, BrotherBleIdentifier, BrotherBluetoothClassicIdentifier,
    BrotherStatusIdentifier, BrotherUsbIdentifier, Connections, WifiDirectIdentifier,
    WifiDirectPasswordPolicy, WifiDirectProtocol,
};
use serde::Serialize;

/// Status frame byte 3 identifying the QL2 series (`'D'`, `0x44`).
pub const QL2_SERIES_CODE: u8 = 0x44;
/// Confirmed protocol version shared by all 6 QL2 models.
pub const QL2_PROTOCOL_VERSION: u8 = 107;
/// Leading `0x00` invalidate byte count sent before `ESC @` at job start and before `ESC i CAN`.
pub const QL2_INVALIDATE_BYTES: usize = 661;
/// Official Brother USB Vendor ID.
pub const BROTHER_USB_VID: u16 = 0x04F9;
/// Raw TCP print port for networked QL2 models (`QL-2140NW`, `QL-2150NWB`, `QL-4150NWB`).
pub const QL2_TCP_PORT: u16 = 9100;
/// Standard Bluetooth Classic Serial Port Profile (SPP / RFCOMM) UUID.
pub const BROTHER_BT_SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";
/// BLE GATT primary service UUID for BLE-capable QL2 models (`QL-2150NWB`, `QL-4150NWB`).
pub const QL2_BLE_SERVICE_UUID: &str = "a76eb9e0-f3ac-4990-84cf-3a94d2426b2b";
/// BLE GATT notify characteristic UUID (printer -> host).
pub const QL2_BLE_RX_UUID: &str = "a76eb9e1-f3ac-4990-84cf-3a94d2426b2b";
/// BLE GATT write characteristic UUID (host -> printer).
pub const QL2_BLE_TX_UUID: &str = "a76eb9e2-f3ac-4990-84cf-3a94d2426b2b";
/// BLE GATT auxiliary characteristics present on the QL2 GATT service.
pub const QL2_BLE_AUX_E3_UUID: &str = "a76eb9e3-f3ac-4990-84cf-3a94d2426b2b";
pub const QL2_BLE_AUX_E4_UUID: &str = "a76eb9e4-f3ac-4990-84cf-3a94d2426b2b";
/// Brother SNMP OID returning the 32-byte status block over UDP 161.
pub const BROTHER_SNMP_STATUS_OID: [u32; 14] = [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 6, 1, 0];
/// Dotted string form of [`BROTHER_SNMP_STATUS_OID`].
pub const BROTHER_SNMP_STATUS_OID_STR: &str = "1.3.6.1.4.1.2435.3.3.9.1.6.1.0";
/// Brother SNMP OID returning the raw 154-byte BSON media-chip document over UDP 161.
pub const BROTHER_SNMP_MEDIA_CHIP_OID: [u32; 17] =
    [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 8, 1, 50, 1, 2, 1];
/// Dotted string form of [`BROTHER_SNMP_MEDIA_CHIP_OID`].
pub const BROTHER_SNMP_MEDIA_CHIP_OID_STR: &str = "1.3.6.1.4.1.2435.3.3.9.1.8.1.50.1.2.1";
/// Standard Host-Resources MIB `hrPrinterStatus` OID (`3` = idle, `4` = printing).
pub const HR_PRINTER_STATUS_OID: [u32; 12] = [1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 1, 1];

const BT_CLASSIC_QL2: BrotherBluetoothClassicIdentifier = BrotherBluetoothClassicIdentifier {
    spp_uuid: BROTHER_BT_SPP_UUID,
    insecure_rfcomm: false,
    name_filters: &[],
    status_command: "1B 69 53",
};

const BLE_QL2: BrotherBleIdentifier = BrotherBleIdentifier {
    service_uuid: QL2_BLE_SERVICE_UUID,
    tx_uuid: QL2_BLE_TX_UUID,
    rx_uuid: QL2_BLE_RX_UUID,
    write_notify_uuid: Some(QL2_BLE_AUX_E3_UUID),
    notify_uuid: Some(QL2_BLE_AUX_E4_UUID),
    cccd_uuid: Some("00002902-0000-1000-8000-00805f9b34fb"),
    mtu_request: Some(512),
    local_name_pattern: None,
};

const USB_PIDS_2010: &[u16] = &[0x2227];
const USB_PIDS_2110: &[u16] = &[0x2228];
const USB_PIDS_2140NW: &[u16] = &[0x2229];
const USB_PIDS_2150NWB: &[u16] = &[0x222A];
const USB_PIDS_4110: &[u16] = &[0x222B];
const USB_PIDS_4150NWB: &[u16] = &[0x222C];

/// Physical print-head alignment across the roll width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2HeadAlignment {
    /// Narrow media are anchored near pin 0 (small left offset, large right offset).
    LeftAligned,
}

/// Feed-direction resolution and continuous-roll length/margin limits.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ql2FeedLimits {
    /// Resolution along the feed direction in dots per inch (300 or 600).
    pub feed_dpi: u32,
    /// Smallest and largest feed margin on each end of a continuous label, in dots (`3..=127 mm`).
    pub margin_dots: (u16, u16),
    /// Shortest and longest total continuous label length (raster lines + `2 * margin_dots`),
    /// in dots at `feed_dpi`.
    pub total_length_dots: (u32, u32),
    /// Shortest and longest continuous label length in millimetres (`12.7..=1000` or `25.4..=3000`).
    pub length_mm: (f64, f64),
}

/// Per-model cutter hardware capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ql2CutterCapabilities {
    /// `ESC i M` bit 6 (`0x40`) automatic periodic cut (`false` on `QL-2010`).
    pub auto_cut: bool,
    /// Maximum interval accepted by `ESC i A` (`99` when `auto_cut` is supported, `0` otherwise).
    pub cut_every_max: u8,
    /// `ESC i K` bit 3 (`0x08`) cut at end of job.
    pub cut_at_end: bool,
    /// Half-cut is not present on QL2 models.
    pub half_cut: bool,
    /// Chain print is not present on QL2 models.
    pub chain_print: bool,
}

/// Confirmed per-model print option capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ql2OptionCapabilities {
    /// Black/red two-color printing on 62 mm red/black rolls (`QL-2110` / `2140NW` / `2150NWB`).
    pub two_color_black_red: bool,
    /// `ESC i K` bit 6 (`0x40`, 300×600 dpi monochrome only; `QL-2110` / `2140NW` / `2150NWB`).
    pub high_resolution_600: bool,
    /// `ESC i z` valid flag `0x40` (quality priority vs double-speed).
    pub print_quality_priority: bool,
    /// Dynamic density range (`-5..=+5`) encoded by `ESC i U h 00 <d>` (plus default `0xFF`).
    pub density_range: (i8, i8),
    /// Maximum UTF-8 byte length accepted by `ESC i DC1 S d 01`.
    pub custom_record_max_bytes: usize,
    /// Mirroring is performed in software by reversing raster columns.
    pub software_mirror: bool,
}

/// Per-model wire-protocol capabilities driving encoding and status decoding without name checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ql2ProtocolCapabilities {
    pub protocol_version: u8,
    pub invalidate_bytes: usize,
    /// `M 02` TIFF PackBits compression with `g` / `Z` framing.
    pub supports_tiff: bool,
    /// `M 06` Mode 9 delta-row compression when status byte 15 bit 0 (`0x01`) is reported.
    pub supports_mode9: bool,
    /// QL2 omits the legacy `1B 5E 40` Mode 9 initialization command.
    pub mode9_init_cmd_unavailable: bool,
    /// QL2 Mode 9 always encodes the full physical print-head byte width (`90` or `160`).
    pub mode9_all_head_pins: bool,
    /// QL2 Mode 9 flips raster lines horizontally before encoding.
    pub mode9_flip_horizontal: bool,
    /// Per-line compressed-size ceiling triggering full-line literal Replace fallback in Mode 9.
    pub mode9_max_compressed_bytes: usize,
    /// Chunk flush threshold for `1B 5E 39 <len_lo> <len_hi>` Mode 9 transfer blocks.
    pub mode9_chunk_bytes: usize,
    /// `ESC i p 01|00` stored-up print mode command.
    pub supports_stored_up_print: bool,
    /// Media chip query (`1B 69 11 49 4C 00 00 00` over local links; SNMP OID over network).
    pub supports_media_chip: bool,
    /// `ESC i L` line-control + `ESC i C` color-info commands (both mono and bi-color).
    pub supports_color_info_v2: bool,
    /// Supported bitmask in status frame byte 8 (`error_1`).
    pub status_error1_mask: u8,
    /// Supported bitmask in status frame byte 9 (`error_2`).
    pub status_error2_mask: u8,
}

/// Additional QL2 transport metadata complementing [`BrotherAgentIdentifiers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ql2TransportMeta {
    pub tcp_port: Option<u16>,
    pub snmp_status_oid: Option<&'static [u32]>,
    pub snmp_media_chip_oid: Option<&'static [u32]>,
    pub ble_aux_uuids: Option<(&'static str, &'static str)>,
}

/// Media-catalog subset flags for a QL2 model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ql2MediaSupport {
    pub max_width_mm: f64,
    /// 54 mm continuous tape (`false` on `QL-2010`, `true` on `QL-21xx` / `QL-41xx`).
    pub supports_54mm: bool,
    /// Round die-cut labels (`12 mm Dia`, `24 mm Dia`; `false` on `QL-2010`).
    pub supports_round_labels: bool,
    /// Special die-cut labels (Price Tag, Wristband, Self-Expiring; `false` on `QL-2010`).
    pub supports_special_die_cut: bool,
    /// 4-inch wide media (`90 mm`, `101.6×50 mm`, `103.6 mm`, `103.6×164 mm`).
    pub supports_4inch_media: bool,
}

/// Complete hardware, transport, and protocol specification of one Brother QL2 (`ql2-bson`) model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ql2Model {
    pub name: &'static str,
    pub display_name: &'static str,
    pub series_code: u8,
    pub model_code: u8,
    /// Total physical print-head pins across the roll (`720` or `1280`).
    pub head_pins: u32,
    /// Bytes per uncompressed raster line (`head_pins / 8`: `90` or `160`).
    pub line_bytes: usize,
    /// Print-head resolution across the roll in DPI (always `300`).
    pub head_dpi: u32,
    /// Physical alignment of narrow rolls across the print head (left-aligned on all QL2 models).
    pub head_alignment: Ql2HeadAlignment,
    /// Standard 300×300 dpi feed geometry and continuous-length limits.
    pub standard_feed: Ql2FeedLimits,
    /// Optional 300×600 dpi high-resolution feed geometry (`QL-2110` / `2140NW` / `2150NWB` only).
    pub high_res_feed: Option<Ql2FeedLimits>,
    /// Official editor maximum copies per job.
    pub max_copies: u16,
    pub connections: Connections,
    pub agent_identifiers: BrotherAgentIdentifiers,
    pub transport: Ql2TransportMeta,
    pub cutter: Ql2CutterCapabilities,
    pub options: Ql2OptionCapabilities,
    pub protocol: Ql2ProtocolCapabilities,
    pub media_support: Ql2MediaSupport,
}

impl Ql2Model {
    /// Whether this model has LAN or Wi-Fi support reachable via TCP 9100 + SNMP UDP 161.
    pub const fn is_networked(&self) -> bool {
        self.connections.has_network()
    }

    /// Whether this model uses the 4-inch 1280-pin print head (`QL-4110`, `QL-4150NWB`).
    pub const fn is_4inch(&self) -> bool {
        self.head_pins == 1_280
    }

    /// Whether this model has Classic Bluetooth SPP support.
    pub const fn supports_bluetooth_classic(&self) -> bool {
        self.connections.bluetooth_classic
    }

    /// Whether this model has BLE GATT support.
    pub const fn supports_ble(&self) -> bool {
        self.connections.ble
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

const FEED_720_STANDARD: Ql2FeedLimits = Ql2FeedLimits {
    feed_dpi: 300,
    margin_dots: (35, 1_500),
    total_length_dots: (150, 11_811),
    length_mm: (12.7, 1_000.0),
};

const FEED_720_HIGH_RES: Ql2FeedLimits = Ql2FeedLimits {
    feed_dpi: 600,
    margin_dots: (70, 3_000),
    total_length_dots: (300, 23_622),
    length_mm: (12.7, 1_000.0),
};

const FEED_1280_STANDARD: Ql2FeedLimits = Ql2FeedLimits {
    feed_dpi: 300,
    margin_dots: (35, 1_500),
    total_length_dots: (300, 35_433),
    length_mm: (25.4, 3_000.0),
};

// Error bitmasks confirmed from official application status evaluation:
// error_1: bits 0 (no media), 1 (end of media), 2 (cutter/jam), 3 (weak battery), 4 (in use),
//          5 (turned off), 6 (wrong adapter), 7 (high-voltage/hardware fault) -> 0xFF
// error_2: bits 0 (replace media), 1 (buffer full), 2 (comm error), 4 (cover open),
//          5 (overheated), 6 (cannot feed / empty), 7 (system error) -> 0xF7
const ERR1_MASK_QL2: u8 = 0xFF;
const ERR2_MASK_QL2: u8 = 0xF7;

const PROTO_QL2: Ql2ProtocolCapabilities = Ql2ProtocolCapabilities {
    protocol_version: QL2_PROTOCOL_VERSION,
    invalidate_bytes: QL2_INVALIDATE_BYTES,
    supports_tiff: true,
    supports_mode9: true,
    mode9_init_cmd_unavailable: true,
    mode9_all_head_pins: true,
    mode9_flip_horizontal: true,
    mode9_max_compressed_bytes: 94,
    mode9_chunk_bytes: 661,
    supports_stored_up_print: true,
    supports_media_chip: true,
    supports_color_info_v2: true,
    status_error1_mask: ERR1_MASK_QL2,
    status_error2_mask: ERR2_MASK_QL2,
};

const CUTTER_NONE: Ql2CutterCapabilities = Ql2CutterCapabilities {
    auto_cut: false,
    cut_every_max: 0,
    cut_at_end: true,
    half_cut: false,
    chain_print: false,
};

const CUTTER_AUTO: Ql2CutterCapabilities = Ql2CutterCapabilities {
    auto_cut: true,
    cut_every_max: 99,
    cut_at_end: true,
    half_cut: false,
    chain_print: false,
};

const OPTS_MONO_300: Ql2OptionCapabilities = Ql2OptionCapabilities {
    two_color_black_red: false,
    high_resolution_600: false,
    print_quality_priority: true,
    density_range: (-5, 5),
    custom_record_max_bytes: 64,
    software_mirror: true,
};

const OPTS_QL21XX: Ql2OptionCapabilities = Ql2OptionCapabilities {
    two_color_black_red: true,
    high_resolution_600: true,
    ..OPTS_MONO_300
};

const TRANSPORT_USB_ONLY: Ql2TransportMeta = Ql2TransportMeta {
    tcp_port: None,
    snmp_status_oid: None,
    snmp_media_chip_oid: None,
    ble_aux_uuids: None,
};

const TRANSPORT_NET: Ql2TransportMeta = Ql2TransportMeta {
    tcp_port: Some(QL2_TCP_PORT),
    snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
    snmp_media_chip_oid: Some(&BROTHER_SNMP_MEDIA_CHIP_OID),
    ble_aux_uuids: None,
};

const TRANSPORT_NET_BLE: Ql2TransportMeta = Ql2TransportMeta {
    tcp_port: Some(QL2_TCP_PORT),
    snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
    snmp_media_chip_oid: Some(&BROTHER_SNMP_MEDIA_CHIP_OID),
    ble_aux_uuids: Some((QL2_BLE_AUX_E3_UUID, QL2_BLE_AUX_E4_UUID)),
};

const QL2_DIRECT_PREFIXES: &[&str] = &["DIRECT-"];

const fn wifi_direct_ql2(ssid_model_tokens: &'static [&'static str]) -> WifiDirectIdentifier {
    WifiDirectIdentifier {
        protocol: WifiDirectProtocol::BrotherQl2SnmpTcp9100,
        ssid_prefixes: QL2_DIRECT_PREFIXES,
        ssid_model_tokens,
        default_password_policy: WifiDirectPasswordPolicy::BrotherPrefixSerial5Once,
        default_password_hint: Some("111"),
        fallback_ip: None,
        tcp_port: QL2_TCP_PORT,
    }
}

const fn usb_id(pids: &'static [u16]) -> BrotherUsbIdentifier {
    BrotherUsbIdentifier {
        vid: BROTHER_USB_VID,
        pids,
        editor_lite_pids: &[],
        device_id_model: None,
        pid_conflict_note: None,
    }
}

pub static QL_2010: Ql2Model = Ql2Model {
    name: "QL-2010",
    display_name: "Brother QL-2010",
    series_code: QL2_SERIES_CODE,
    model_code: 0x32,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    head_alignment: Ql2HeadAlignment::LeftAligned,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: None,
    max_copies: 9_999,
    connections: Connections {
        lan: false,
        wifi: false,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: BrotherAgentIdentifiers {
        usb: Some(usb_id(USB_PIDS_2010)),
        status: BrotherStatusIdentifier {
            series_code: QL2_SERIES_CODE,
            model_code: 0x32,
        },
        bluetooth_classic: None,
        ble: None,
        snmp_status_oid: None,
        wifi_direct: None,
    },
    transport: TRANSPORT_USB_ONLY,
    cutter: CUTTER_NONE,
    options: OPTS_MONO_300,
    protocol: PROTO_QL2,
    media_support: Ql2MediaSupport {
        max_width_mm: 62.0,
        supports_54mm: false,
        supports_round_labels: false,
        supports_special_die_cut: false,
        supports_4inch_media: false,
    },
};

pub static QL_2110: Ql2Model = Ql2Model {
    name: "QL-2110",
    display_name: "Brother QL-2110",
    series_code: QL2_SERIES_CODE,
    model_code: 0x33,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    head_alignment: Ql2HeadAlignment::LeftAligned,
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
    agent_identifiers: BrotherAgentIdentifiers {
        usb: Some(usb_id(USB_PIDS_2110)),
        status: BrotherStatusIdentifier {
            series_code: QL2_SERIES_CODE,
            model_code: 0x33,
        },
        bluetooth_classic: None,
        ble: None,
        snmp_status_oid: None,
        wifi_direct: None,
    },
    transport: TRANSPORT_USB_ONLY,
    cutter: CUTTER_AUTO,
    options: OPTS_QL21XX,
    protocol: PROTO_QL2,
    media_support: Ql2MediaSupport {
        max_width_mm: 62.0,
        supports_54mm: true,
        supports_round_labels: true,
        supports_special_die_cut: true,
        supports_4inch_media: false,
    },
};

pub static QL_2140NW: Ql2Model = Ql2Model {
    name: "QL-2140NW",
    display_name: "Brother QL-2140NW",
    series_code: QL2_SERIES_CODE,
    model_code: 0x34,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    head_alignment: Ql2HeadAlignment::LeftAligned,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: Some(FEED_720_HIGH_RES),
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: true,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: BrotherAgentIdentifiers {
        usb: Some(usb_id(USB_PIDS_2140NW)),
        status: BrotherStatusIdentifier {
            series_code: QL2_SERIES_CODE,
            model_code: 0x34,
        },
        bluetooth_classic: None,
        ble: None,
        snmp_status_oid: Some(BROTHER_SNMP_STATUS_OID_STR),
        wifi_direct: Some(wifi_direct_ql2(&["QL-2140NW"])),
    },
    transport: TRANSPORT_NET,
    cutter: CUTTER_AUTO,
    options: OPTS_QL21XX,
    protocol: PROTO_QL2,
    media_support: QL_2110.media_support,
};

pub static QL_2150NWB: Ql2Model = Ql2Model {
    name: "QL-2150NWB",
    display_name: "Brother QL-2150NWB",
    series_code: QL2_SERIES_CODE,
    model_code: 0x35,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    head_alignment: Ql2HeadAlignment::LeftAligned,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: Some(FEED_720_HIGH_RES),
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: true,
        usb: true,
        bluetooth_classic: true,
        ble: true,
    },
    agent_identifiers: BrotherAgentIdentifiers {
        usb: Some(usb_id(USB_PIDS_2150NWB)),
        status: BrotherStatusIdentifier {
            series_code: QL2_SERIES_CODE,
            model_code: 0x35,
        },
        bluetooth_classic: Some(BT_CLASSIC_QL2),
        ble: Some(BLE_QL2),
        snmp_status_oid: Some(BROTHER_SNMP_STATUS_OID_STR),
        wifi_direct: Some(wifi_direct_ql2(&["QL-2150NWB"])),
    },
    transport: TRANSPORT_NET_BLE,
    cutter: CUTTER_AUTO,
    options: OPTS_QL21XX,
    protocol: PROTO_QL2,
    media_support: QL_2110.media_support,
};

pub static QL_4110: Ql2Model = Ql2Model {
    name: "QL-4110",
    display_name: "Brother QL-4110",
    series_code: QL2_SERIES_CODE,
    model_code: 0x36,
    head_pins: 1_280,
    line_bytes: 160,
    head_dpi: 300,
    head_alignment: Ql2HeadAlignment::LeftAligned,
    standard_feed: FEED_1280_STANDARD,
    high_res_feed: None,
    max_copies: 9_999,
    connections: Connections {
        lan: false,
        wifi: false,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: BrotherAgentIdentifiers {
        usb: Some(usb_id(USB_PIDS_4110)),
        status: BrotherStatusIdentifier {
            series_code: QL2_SERIES_CODE,
            model_code: 0x36,
        },
        bluetooth_classic: None,
        ble: None,
        snmp_status_oid: None,
        wifi_direct: None,
    },
    transport: TRANSPORT_USB_ONLY,
    cutter: CUTTER_AUTO,
    options: OPTS_MONO_300,
    protocol: PROTO_QL2,
    media_support: Ql2MediaSupport {
        max_width_mm: 103.6,
        supports_54mm: true,
        supports_round_labels: true,
        supports_special_die_cut: true,
        supports_4inch_media: true,
    },
};

pub static QL_4150NWB: Ql2Model = Ql2Model {
    name: "QL-4150NWB",
    display_name: "Brother QL-4150NWB",
    series_code: QL2_SERIES_CODE,
    model_code: 0x37,
    head_pins: 1_280,
    line_bytes: 160,
    head_dpi: 300,
    head_alignment: Ql2HeadAlignment::LeftAligned,
    standard_feed: FEED_1280_STANDARD,
    high_res_feed: None,
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: true,
        usb: true,
        bluetooth_classic: true,
        ble: true,
    },
    agent_identifiers: BrotherAgentIdentifiers {
        usb: Some(usb_id(USB_PIDS_4150NWB)),
        status: BrotherStatusIdentifier {
            series_code: QL2_SERIES_CODE,
            model_code: 0x37,
        },
        bluetooth_classic: Some(BT_CLASSIC_QL2),
        ble: Some(BLE_QL2),
        snmp_status_oid: Some(BROTHER_SNMP_STATUS_OID_STR),
        wifi_direct: Some(wifi_direct_ql2(&["QL-4150NWB"])),
    },
    transport: TRANSPORT_NET_BLE,
    cutter: CUTTER_AUTO,
    options: OPTS_MONO_300,
    protocol: PROTO_QL2,
    media_support: QL_4110.media_support,
};

/// All 6 confirmed Brother QL2 (`ql2-bson`) models.
pub const MODELS: &[&Ql2Model] = &[
    &QL_2010,
    &QL_2110,
    &QL_2140NW,
    &QL_2150NWB,
    &QL_4110,
    &QL_4150NWB,
];

fn strip_brother_prefix(name: &str) -> &str {
    let trimmed = name.trim();
    trimmed
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("Brother"))
        .map_or(trimmed, |_| trimmed[7..].trim_start())
}

/// Finds a QL2 model by canonical name with optional `"Brother "` prefix (case-insensitive).
pub fn find_by_name(name: &str) -> Option<&'static Ql2Model> {
    let candidate = strip_brother_prefix(name);
    MODELS
        .iter()
        .copied()
        .find(|model| model.name.eq_ignore_ascii_case(candidate))
}

/// Finds a QL2 model by status frame series code (byte 3) and model code (byte 4).
pub fn find_by_code(series_code: u8, model_code: u8) -> Option<&'static Ql2Model> {
    MODELS
        .iter()
        .copied()
        .find(|model| model.series_code == series_code && model.model_code == model_code)
}

/// Finds a QL2 model by USB Vendor ID and Product ID.
pub fn find_by_usb_pid(vid: u16, pid: u16) -> Option<&'static Ql2Model> {
    MODELS.iter().copied().find(|model| {
        model
            .agent_identifiers
            .usb
            .is_some_and(|usb| usb.vid == vid && usb.pids.contains(&pid))
    })
}
