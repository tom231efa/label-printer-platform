//! Legacy Brother QL (`ql-g`) model profiles (`QL-580N`, `QL-700`, `QL-710W`, `QL-720NW`,
//! `QL-1060N`).
//!
//! All values come from official Brother references:
//! - Brother QL-500/550/560/570/580N/650TD/700/1050/1060N Raster Command Reference
//! - Brother QL-600 / QL-710W / QL-720NW Raster Command Reference v1.02
use super::{
    BROTHER_SNMP_STATUS_OID, ERR1_MASK_QL600_8XX, ERR2_MASK_ALL_QL, FEED_720_HIGH_RES,
    FEED_720_STANDARD, OPTS_QL11XX, OPTS_QL600, QL_600, QL_1115NWB, QL_SERIES_CODE, QL_TCP_PORT,
    QlFeedLimits, QlModel, QlProtocolCapabilities, QlTransportMeta, SRC_QL600, usb_id,
};
use crate::models::{AgentIdentifiers, Connections};

const SRC_QL_LEGACY: &str =
    "Brother QL-500/550/560/570/580N/650TD/700/1050/1060N Raster Command Reference";

// QL-1050/1060N continuous tape limits: 25 mm (295 dots) to 3000 mm (35433 dots) at 300 dpi.
const FEED_1060N_STANDARD: QlFeedLimits = QlFeedLimits {
    feed_dpi: 300,
    margin_dots: (35, 1_500),
    length_dots: (295, 35_433),
};

// Legacy QL-580N / QL-700 / QL-1060N documented status error masks (Reference pp. 13-14):
// - error_1: bits 0 (no media), 1 (end of media), 2 (cutter jam), plus bit 7 (fan) on QL-1060N.
// - error_2: bits 2 (transmission), 4 (cover open), 6 (cannot feed), 7 (system).
const ERR1_MASK_QL580_700: u8 = 0x01 | 0x02 | 0x04;
const ERR1_MASK_QL1060N: u8 = 0x01 | 0x02 | 0x04 | 0x80;
const ERR2_MASK_QL580_700_1060N: u8 = 0x04 | 0x10 | 0x40 | 0x80;

pub static QL_580N: QlModel = QlModel {
    name: "QL-580N",
    display_name: "Brother QL-580N",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x33,
    head_pins: 720,
    line_bytes: 90,
    head_dpi: 300,
    standard_feed: FEED_720_STANDARD,
    high_res_feed: Some(FEED_720_HIGH_RES),
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: false,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x2029)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: false,
        editor_lite_pids: &[],
        wireless_direct: Some(false),
    },
    options: OPTS_QL600,
    protocol: QlProtocolCapabilities {
        invalidate_bytes: 200,
        supports_command_mode_switch: true,
        supports_compression: true,
        supports_zero_raster: true,
        supports_auto_status_notify_cmd: false,
        auto_status_notify_default: None,
        default_command_mode: 0x00,
        reset_mode_at_job_end: false,
        status_byte6_reserved: 0x00,
        status_byte14_sensor: None,
        status_error1_mask: ERR1_MASK_QL580_700,
        status_error2_mask: ERR2_MASK_QL580_700_1060N,
        media_60x86_length_code: 87,
        die_cut_12dia_margin_dots: 35,
    },
    media_support: QL_600.media_support,
    source: SRC_QL_LEGACY,
};

pub static QL_700: QlModel = QlModel {
    name: "QL-700",
    display_name: "Brother QL-700",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x35,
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
        usb: Some(usb_id(0x2042)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: None,
        snmp_status_oid: None,
        usb_mass_storage_editor_lite: true,
        editor_lite_pids: &[0x2049],
        wireless_direct: Some(false),
    },
    options: OPTS_QL600,
    protocol: QlProtocolCapabilities {
        invalidate_bytes: 200,
        supports_command_mode_switch: false,
        supports_compression: false,
        supports_zero_raster: false,
        supports_auto_status_notify_cmd: false,
        auto_status_notify_default: None,
        default_command_mode: 0x01,
        reset_mode_at_job_end: false,
        status_byte6_reserved: 0x00,
        status_byte14_sensor: None,
        status_error1_mask: ERR1_MASK_QL580_700,
        status_error2_mask: ERR2_MASK_QL580_700_1060N,
        media_60x86_length_code: 87,
        die_cut_12dia_margin_dots: 35,
    },
    media_support: QL_600.media_support,
    source: SRC_QL_LEGACY,
};

pub static QL_710W: QlModel = QlModel {
    name: "QL-710W",
    display_name: "Brother QL-710W",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x36,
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
        usb: Some(usb_id(0x2043)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: true,
        editor_lite_pids: &[],
        // Infrastructure + legacy IBSS Ad-hoc only; no SoftAP Wireless Direct.
        wireless_direct: Some(false),
    },
    options: OPTS_QL600,
    protocol: QlProtocolCapabilities {
        invalidate_bytes: 200,
        supports_command_mode_switch: true,
        supports_compression: true,
        supports_zero_raster: true,
        supports_auto_status_notify_cmd: false,
        auto_status_notify_default: None,
        default_command_mode: 0x00,
        reset_mode_at_job_end: false,
        status_byte6_reserved: 0x30,
        status_byte14_sensor: Some(0x3F),
        status_error1_mask: ERR1_MASK_QL600_8XX,
        status_error2_mask: ERR2_MASK_ALL_QL,
        media_60x86_length_code: 87,
        die_cut_12dia_margin_dots: 0,
    },
    media_support: QL_600.media_support,
    source: SRC_QL600,
};

pub static QL_720NW: QlModel = QlModel {
    name: "QL-720NW",
    display_name: "Brother QL-720NW",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x37,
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
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x2044)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: true,
        editor_lite_pids: &[],
        // Infrastructure + legacy IBSS Ad-hoc only; no SoftAP Wireless Direct.
        wireless_direct: Some(false),
    },
    options: OPTS_QL600,
    protocol: QL_710W.protocol,
    media_support: QL_600.media_support,
    source: SRC_QL600,
};

pub static QL_1060N: QlModel = QlModel {
    name: "QL-1060N",
    display_name: "Brother QL-1060N",
    aliases: &[],
    series_code: QL_SERIES_CODE,
    model_code: 0x34,
    head_pins: 1_296,
    line_bytes: 162,
    head_dpi: 300,
    standard_feed: FEED_1060N_STANDARD,
    high_res_feed: None,
    max_copies: 9_999,
    connections: Connections {
        lan: true,
        wifi: false,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(usb_id(0x202A)),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    },
    transport: QlTransportMeta {
        tcp_port: Some(QL_TCP_PORT),
        snmp_status_oid: Some(&BROTHER_SNMP_STATUS_OID),
        usb_mass_storage_editor_lite: false,
        editor_lite_pids: &[],
        wireless_direct: Some(false),
    },
    options: OPTS_QL11XX,
    protocol: QlProtocolCapabilities {
        invalidate_bytes: 350,
        supports_command_mode_switch: true,
        supports_compression: true,
        supports_zero_raster: true,
        supports_auto_status_notify_cmd: false,
        auto_status_notify_default: None,
        default_command_mode: 0x00,
        reset_mode_at_job_end: false,
        status_byte6_reserved: 0x00,
        status_byte14_sensor: None,
        status_error1_mask: ERR1_MASK_QL1060N,
        status_error2_mask: ERR2_MASK_QL580_700_1060N,
        media_60x86_length_code: 87,
        die_cut_12dia_margin_dots: 0,
    },
    media_support: QL_1115NWB.media_support,
    source: SRC_QL_LEGACY,
};
