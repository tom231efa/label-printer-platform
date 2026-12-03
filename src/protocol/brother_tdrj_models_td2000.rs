//! Model table entries for the Brother `td-g-2000` family (8 models).
use super::{
    AutoStatusModeSupport, BatteryFormat, CancelCommand, OptionalConnections, PaperTableId,
    TdModernSubseries, TdRjCapabilities, TdRjFamily, TdRjLimits, TdRjModel, conn, ids,
    wifi_direct_formula, with_wifi_direct,
};
use crate::models::Connections;

const NOTIFY_TD2000: &[u8] = &[0x03, 0x04, 0x05, 0x07];

const OPT_RS232: OptionalConnections = OptionalConnections {
    wired_lan_cradle: false,
    wifi_module: false,
    bluetooth_module: false,
    serial_rs232c: true,
};
const OPT_TD21X0: OptionalConnections = OptionalConnections {
    wired_lan_cradle: false,
    wifi_module: true,
    bluetooth_module: true,
    serial_rs232c: true,
};

const fn td2000_caps(peeler: bool) -> TdRjCapabilities {
    TdRjCapabilities {
        supports_continuous: true,
        supports_die_cut: true,
        supports_black_mark: true,
        linerless: false,
        supports_auto_cut: false,
        supports_cut_every_n: false,
        supports_cut_at_end: false,
        supports_peeler: peeler,
        supports_rotate_180: true,
        supports_quality_priority: true,
        supports_wait_time: false,
        supports_mirror_software: true,
        supports_tiff_compression: true,
        auto_status_cmd: AutoStatusModeSupport::Unsupported,
        suppresses_notifications_on_recovery_flag: false,
        requires_mode_restore_trailer: false,
        cancel_command: CancelCommand::EscAt,
        supports_country_code_variants: false,
        expected_mode_byte: None,
        battery_format: BatteryFormat::Legacy0To4,
        error_1_mask: 0x01 | 0x02 | 0x10,
        error_2_mask: 0x01 | 0x04 | 0x10 | 0x40 | 0x80,
        supported_notifications: NOTIFY_TD2000,
    }
}

const fn limits_td2000(dpi: u16) -> TdRjLimits {
    if dpi == 203 {
        TdRjLimits {
            min_raster_lines: 96,
            max_raster_lines: 7992,
            min_peeler_lines: None,
            min_cutter_lines: None,
            min_continuous_margin_dots: 24,
            max_continuous_margin_dots: 1015,
            max_copies_spec: 9999,
        }
    } else {
        TdRjLimits {
            min_raster_lines: 142,
            max_raster_lines: 11811,
            min_peeler_lines: None,
            min_cutter_lines: None,
            min_continuous_margin_dots: 35,
            max_continuous_margin_dots: 1500,
            max_copies_spec: 9999,
        }
    }
}

#[allow(clippy::too_many_arguments)]
const fn entry(
    short_name: &'static str,
    display_name: &'static str,
    model_code: u8,
    dpi: u16,
    pid: u16,
    connections: Connections,
    optional: OptionalConnections,
    peeler: bool,
) -> TdRjModel {
    let head_pins = if dpi == 203 { 448 } else { 672 };
    TdRjModel {
        short_name,
        display_name,
        family: TdRjFamily::TdG2000,
        modern_subseries: TdModernSubseries::None,
        series_code: 0x35,
        model_code,
        resolution_dpi: dpi,
        head_pins,
        bytes_per_raster_line: head_pins / 8,
        max_width_01mm: 600,
        invalidate_bytes: 200,
        connections,
        optional_connections: optional,
        identifiers: ids(Some(pid), connections, optional),
        capabilities: td2000_caps(peeler),
        limits: limits_td2000(dpi),
        paper_table: if dpi == 203 {
            PaperTableId::Td2000_203
        } else {
            PaperTableId::Td2000_300
        },
    }
}

const USB_ONLY: Connections = conn(false, false, true, false, false);
const USB_LAN: Connections = conn(true, false, true, false, false);
const ALL_CONN: Connections = conn(true, true, true, true, true);

/// All 8 models in the `td-g-2000` family.
pub const TD2000_MODELS: &[TdRjModel] = &[
    entry(
        "TD-2020",
        "Brother TD-2020",
        0x33,
        203,
        0x2055,
        USB_ONLY,
        OPT_RS232,
        false,
    ),
    entry(
        "TD-2030A",
        "Brother TD-2030A",
        0x44,
        300,
        0x20F6,
        USB_ONLY,
        OPT_RS232,
        false,
    ),
    entry(
        "TD-2120N",
        "Brother TD-2120N",
        0x35,
        203,
        0x2057,
        USB_LAN,
        OPT_TD21X0,
        true,
    ),
    entry(
        "TD-2125N",
        "Brother TD-2125N",
        0x45,
        203,
        0x20F7,
        USB_LAN,
        OPT_RS232,
        true,
    ),
    with_wifi_direct(
        entry(
            "TD-2125NWB",
            "Brother TD-2125NWB",
            0x46,
            203,
            0x20F8,
            ALL_CONN,
            OPT_RS232,
            true,
        ),
        wifi_direct_formula(&["TD-2125NWB"], "212"),
    ),
    entry(
        "TD-2130N",
        "Brother TD-2130N",
        0x36,
        300,
        0x2058,
        USB_LAN,
        OPT_TD21X0,
        true,
    ),
    entry(
        "TD-2135N",
        "Brother TD-2135N",
        0x47,
        300,
        0x20F9,
        USB_LAN,
        OPT_RS232,
        true,
    ),
    with_wifi_direct(
        entry(
            "TD-2135NWB",
            "Brother TD-2135NWB",
            0x48,
            300,
            0x20FA,
            ALL_CONN,
            OPT_RS232,
            true,
        ),
        wifi_direct_formula(&["TD-2135NWB"], "213"),
    ),
];

const NOTIFY_TD4000: &[u8] = &[0x03, 0x04];

const CAPS_TD4000: TdRjCapabilities = TdRjCapabilities {
    supports_continuous: true,
    supports_die_cut: true,
    supports_black_mark: false,
    linerless: false,
    supports_auto_cut: true,
    supports_cut_every_n: true,
    supports_cut_at_end: true,
    supports_peeler: false,
    supports_rotate_180: false,
    supports_quality_priority: false,
    supports_wait_time: false,
    supports_mirror_software: true,
    supports_tiff_compression: true,
    auto_status_cmd: AutoStatusModeSupport::Unsupported,
    suppresses_notifications_on_recovery_flag: false,
    requires_mode_restore_trailer: false,
    cancel_command: CancelCommand::EscAt,
    supports_country_code_variants: false,
    expected_mode_byte: None,
    battery_format: BatteryFormat::None,
    error_1_mask: 0x01 | 0x02 | 0x04 | 0x10 | 0x20 | 0x80,
    error_2_mask: 0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x40 | 0x80,
    supported_notifications: NOTIFY_TD4000,
};

const LIMITS_TD4000: TdRjLimits = TdRjLimits {
    min_raster_lines: 228,
    max_raster_lines: 35_433,
    min_peeler_lines: None,
    min_cutter_lines: None,
    min_continuous_margin_dots: 35,
    max_continuous_margin_dots: 1_500,
    max_copies_spec: 9_999,
};

const fn entry_td4000(
    short_name: &'static str,
    display_name: &'static str,
    model_code: u8,
    pid: u16,
    connections: Connections,
) -> TdRjModel {
    TdRjModel {
        short_name,
        display_name,
        family: TdRjFamily::TdG4000,
        modern_subseries: TdModernSubseries::None,
        series_code: 0x35,
        model_code,
        resolution_dpi: 300,
        head_pins: 1_296,
        bytes_per_raster_line: 162,
        max_width_01mm: 1_016,
        invalidate_bytes: 350,
        connections,
        optional_connections: OPT_RS232,
        identifiers: ids(Some(pid), connections, OPT_RS232),
        capabilities: CAPS_TD4000,
        limits: LIMITS_TD4000,
        paper_table: PaperTableId::Td4000_300,
    }
}

/// Both models in the legacy `td-g-4000` family (`TD-4000`, `TD-4100N`).
pub const TD4000_MODELS: &[TdRjModel] = &[
    entry_td4000("TD-4000", "Brother TD-4000", 0x31, 0x2039, USB_ONLY),
    entry_td4000("TD-4100N", "Brother TD-4100N", 0x32, 0x203A, USB_LAN),
];
