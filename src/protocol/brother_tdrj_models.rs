//! Brother TD / RJ protocol family catalog: 54 models and 3 confirmed regional aliases.
//!
//! Parameters come exclusively from Brother official Raster / ESC/P Command References and
//! confirmed official driver behavior:
//! - `td-g-2000`: Raster Command Reference TD-2020/2120N/2130N/2030A/2125N/2125NWB/2135N/2135NWB
//!   v1.01, ESC/P Command Reference RJ/TD Series v3.05
//! - `td-g-modern`: Raster Command Reference TD-23xxD v1.00, Raster Command Reference
//!   TD-4410D..TD-4555DNWBF v1.03, ESC/P Command Reference RJ-42xx/TD-4xxxD/TD-23xx v4.00
//! - `rj-g`: Raster Command Reference RJ-2031..RJ-4255WB v1.06
//!
//! Fields whose values are not published in official documentation (such as USB PIDs omitted from
//! newer Raster Command References) are left as `None`.
use crate::models::{
    Connections, UsbIdentifier, WifiDirectIdentifier, WifiDirectPasswordPolicy, WifiDirectProtocol,
};
use serde::Serialize;
use std::sync::OnceLock;

#[path = "brother_tdrj_models_rj.rs"]
mod rj_data;
#[path = "brother_tdrj_models_td2000.rs"]
mod td2000_data;
#[path = "brother_tdrj_models_tdmodern.rs"]
mod tdmodern_data;

pub use rj_data::RJ_MODELS;
pub use td2000_data::{TD2000_MODELS, TD4000_MODELS};
pub use tdmodern_data::TD_MODERN_MODELS;

/// Official Brother USB vendor ID.
pub const BROTHER_USB_VID: u16 = 0x04F9;

/// Standard Bluetooth Classic Serial Port Profile (SPP) UUID.
pub const BT_CLASSIC_SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";

/// Brother BLE GATT Group A service and characteristic UUIDs (TD-21x5NWB / TD-2350* / TD-4x5xNWB* /
/// RJ-32xx / RJ-42xx).
pub const BLE_GROUP_A_SERVICE_UUID: &str = "a76eb9e0-f3ac-4990-84cf-3a94d2426b2b";
pub const BLE_GROUP_A_FROM_PRINTER_UUID: &str = "a76eb9e1-f3ac-4990-84cf-3a94d2426b2b";
pub const BLE_GROUP_A_TO_PRINTER_UUID: &str = "a76eb9e2-f3ac-4990-84cf-3a94d2426b2b";

/// Raw TCP print port for networked Brother TD / RJ printers.
pub const NETWORK_PRINT_PORT: u16 = 9100;

/// mDNS service type advertised by networked Brother printers.
pub const MDNS_PDL_SERVICE: &str = "_pdl-datastream._tcp.local.";

/// Protocol sub-family determining wire framing, commands, and status semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TdRjFamily {
    /// TD-2000 / TD-2100 desktop thermal raster family (8 models + 1 alias).
    TdG2000,
    /// TD-4000 / TD-4100N legacy 300 dpi desktop thermal raster family (2 models).
    TdG4000,
    /// TD-23xxD and TD-4xxxD modern thermal raster family (30 models + 2 aliases).
    TdGModern,
    /// RJ-2xxx / RJ-30xx / RJ-31xx / RJ-32xx / RJ-40xx / RJ-42xx mobile thermal raster family (21 models).
    RjG,
}

impl TdRjFamily {
    pub const fn id(self) -> &'static str {
        match self {
            Self::TdG2000 => "td-g-2000",
            Self::TdG4000 => "td-g-4000",
            Self::TdGModern => "td-g-modern",
            Self::RjG => "rj-g",
        }
    }

    /// Byte 3 of the 32-byte status block.
    pub const fn series_code(self) -> u8 {
        match self {
            Self::TdG2000 | Self::TdG4000 | Self::TdGModern => 0x35,
            Self::RjG => 0x37,
        }
    }
}

/// Hardware sub-generation inside `td-g-modern` driving status bit masks, default energy ranks,
/// battery byte layout, and minimum peeler length without matching model name strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TdModernSubseries {
    None,
    Td23xx,
    Td4xxxGen1,
    Td4xxxGen2,
}

/// Byte 6 (battery / power supply) encoding in the 32-byte status block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryFormat {
    /// Pure AC-powered model (status byte 6 fixed at `0x00`).
    None,
    /// Legacy `0x00..=0x04` scale (`TD-2000`, `RJ-2xxx`, `RJ-3150(Ai)`).
    Legacy0To4,
    /// TD-23xxD byte 6 values (`20/22/23/24/30/32/33/34/37h`).
    Td23xxByte6,
    /// RJ-32xx bit-packed encoding (`bits 7..5 = 001`, bit 4 AC, `bits 2..0 = 0/1/2/3/4`).
    RjModern,
    /// RJ-42xx bit-packed encoding (same as `RjModern` plus `bits 2..0 = 7` for no battery).
    RjModernWithNoBattery,
}

/// Support and factory default of `ESC i !` (`1B 69 21 {n1}` automatic status notification switch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoStatusModeSupport {
    /// Command is unsupported and must not be transmitted.
    Unsupported,
    /// Command is supported; `factory_default_notify` records whether factory power-on default is
    /// `0x00` (Notify) or `0x01` (Do not notify).
    Supported { factory_default_notify: bool },
}

/// Supported job cancellation command sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelCommand {
    /// `ESC @` (`1B 40`).
    EscAt,
    /// `ESC i CAN` (`1B 69 18`).
    EscICan,
}

impl CancelCommand {
    pub const fn bytes(self) -> &'static [u8] {
        match self {
            Self::EscAt => &[0x1B, 0x40],
            Self::EscICan => &[0x1B, 0x69, 0x18],
        }
    }
}

/// Optional accessory interfaces not covered by built-in `crate::models::Connections`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct OptionalConnections {
    pub wired_lan_cradle: bool,
    pub wifi_module: bool,
    pub bluetooth_module: bool,
    pub serial_rs232c: bool,
}

impl OptionalConnections {
    pub const NONE: Self = Self {
        wired_lan_cradle: false,
        wifi_module: false,
        bluetooth_module: false,
        serial_rs232c: false,
    };
}

/// USB recognition information for Brother TD / RJ printers.
///
/// Newer Raster Command References omit per-model USB PIDs, so `pid` is `None` for models without
/// a published PID; local agents identify those devices using `VID = 0x04F9`, IEEE-1284 `MDL:`,
/// and the 32-byte status series/model code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherUsbIdentifier {
    pub vid: u16,
    pub pid: Option<u16>,
}

impl BrotherUsbIdentifier {
    /// Converts to the platform-wide `crate::models::UsbIdentifier` when a confirmed PID exists.
    pub const fn to_platform_usb(self, device_id_model: &'static str) -> Option<UsbIdentifier> {
        match self.pid {
            Some(pid) => Some(UsbIdentifier {
                vid: self.vid,
                pid,
                device_id_model,
                hardware_id: None,
            }),
            None => None,
        }
    }
}

/// Bluetooth Classic SPP recognition identifier for Brother printers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherBtClassicIdentifier {
    pub spp_uuid: &'static str,
}

/// Brother BLE Group A GATT recognition identifier (distinct from Epson's BLE structure).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherBleIdentifier {
    pub service_uuid: &'static str,
    pub from_printer_uuid: &'static str,
    pub to_printer_uuid: &'static str,
}

pub const BT_CLASSIC_SPP: BrotherBtClassicIdentifier = BrotherBtClassicIdentifier {
    spp_uuid: BT_CLASSIC_SPP_UUID,
};

pub const BLE_GROUP_A: BrotherBleIdentifier = BrotherBleIdentifier {
    service_uuid: BLE_GROUP_A_SERVICE_UUID,
    from_printer_uuid: BLE_GROUP_A_FROM_PRINTER_UUID,
    to_printer_uuid: BLE_GROUP_A_TO_PRINTER_UUID,
};

/// Connection-independent recognition identifiers for discovery and future local-agent support.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TdRjIdentifiers {
    pub usb: BrotherUsbIdentifier,
    pub bluetooth_classic: Option<BrotherBtClassicIdentifier>,
    pub ble: Option<BrotherBleIdentifier>,
    pub mdns_service: Option<&'static str>,
    pub wifi_direct: Option<WifiDirectIdentifier>,
}

/// Identifier selecting a model's built-in standard paper table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaperTableId {
    Td2000_203,
    Td2000_300,
    Td4000_300,
    Td23xx203,
    Td23xx300,
    Td23xxLinerless203,
    Td23xxLinerless300,
    Td4xxxGen1_203,
    Td4xxxGen2_203,
    Td4425Dnf203,
    Td4xxxGen1_300,
    Td4xxxGen2_300,
    Td4555Dnwbf300,
    Rj20xxReceipt,
    Rj21xxLabel,
    Rj3050,
    Rj3150,
    Rj32xx,
    Rj40xx,
    Rj42xxGen1,
    Rj42xxGen2,
}

/// Confirmed hardware and protocol option capabilities for a TD / RJ model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TdRjCapabilities {
    pub supports_continuous: bool,
    pub supports_die_cut: bool,
    pub supports_black_mark: bool,
    pub linerless: bool,
    pub supports_auto_cut: bool,
    pub supports_cut_every_n: bool,
    pub supports_cut_at_end: bool,
    pub supports_peeler: bool,
    pub supports_rotate_180: bool,
    pub supports_quality_priority: bool,
    pub supports_wait_time: bool,
    pub supports_mirror_software: bool,
    pub supports_tiff_compression: bool,
    pub auto_status_cmd: AutoStatusModeSupport,
    /// True on RJ-32xx / RJ-42xx where setting `ESC i z` `n1` bit 7 (`0x80`) suppresses automatic
    /// status notifications during printing (Raster Ref v1.06 p.45 note `*1`).
    pub suppresses_notifications_on_recovery_flag: bool,
    /// True when the job must end with `ESC i a FF` (`1B 69 61 FF`) to restore default mode.
    pub requires_mode_restore_trailer: bool,
    pub cancel_command: CancelCommand,
    /// True when status byte 5 accepts regional country codes `30h` / `31h` / `32h`.
    pub supports_country_code_variants: bool,
    /// Expected fixed status byte 15 (`mode`) when documented, or `None`.
    pub expected_mode_byte: Option<u8>,
    pub battery_format: BatteryFormat,
    /// Confirmed bitmask of defined `error_1` (byte 8) bits for this model.
    pub error_1_mask: u8,
    /// Confirmed bitmask of defined `error_2` (byte 9) bits for this model.
    pub error_2_mask: u8,
    /// Confirmed notification codes (byte 22) emitted by this model.
    pub supported_notifications: &'static [u8],
}

/// Confirmed raster length, margin, and copy limits for a TD / RJ model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TdRjLimits {
    pub min_raster_lines: u32,
    pub max_raster_lines: u32,
    pub min_peeler_lines: Option<u32>,
    pub min_cutter_lines: Option<u32>,
    pub min_continuous_margin_dots: u16,
    pub max_continuous_margin_dots: u16,
    pub max_copies_spec: u16,
}

/// Complete specification entry for one Brother TD / RJ model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TdRjModel {
    pub short_name: &'static str,
    pub display_name: &'static str,
    pub family: TdRjFamily,
    pub modern_subseries: TdModernSubseries,
    pub series_code: u8,
    pub model_code: u8,
    pub resolution_dpi: u16,
    pub head_pins: u16,
    pub bytes_per_raster_line: u16,
    /// Maximum media width in tenths of a millimetre (e.g. `1016` = 101.6 mm).
    pub max_width_01mm: u16,
    pub invalidate_bytes: usize,
    pub connections: Connections,
    pub optional_connections: OptionalConnections,
    pub identifiers: TdRjIdentifiers,
    pub capabilities: TdRjCapabilities,
    pub limits: TdRjLimits,
    pub paper_table: PaperTableId,
}

impl TdRjModel {
    /// True when the model has built-in wired LAN or Wi-Fi.
    pub const fn has_builtin_network(&self) -> bool {
        self.connections.has_network()
    }

    /// True when the model supports TCP/SNMP network printing (built-in LAN/Wi-Fi or optional
    /// wired LAN cradle).
    pub const fn can_use_network(&self) -> bool {
        self.connections.has_network() || self.optional_connections.wired_lan_cradle
    }

    /// Maximum media width in millimetres.
    pub fn max_width_mm(&self) -> f64 {
        f64::from(self.max_width_01mm) / 10.0
    }
}

/// Confirmed regional / variant alias sharing identical protocol and status code with `base_model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TdRjAlias {
    pub short_name: &'static str,
    pub display_name: &'static str,
    pub base_model: &'static str,
    pub family: TdRjFamily,
    pub series_code: u8,
    pub model_code: u8,
    pub reference: &'static str,
}

pub(super) const fn conn(lan: bool, wifi: bool, usb: bool, bt: bool, ble: bool) -> Connections {
    Connections {
        lan,
        wifi,
        usb,
        bluetooth_classic: bt,
        ble,
    }
}

const TDRJ_DIRECT_PREFIXES: &[&str] = &["DIRECT-"];

pub(super) const fn wifi_direct_fixed(
    ssid_model_tokens: &'static [&'static str],
) -> WifiDirectIdentifier {
    WifiDirectIdentifier {
        protocol: WifiDirectProtocol::BrotherSnmpTcp9100,
        ssid_prefixes: TDRJ_DIRECT_PREFIXES,
        ssid_model_tokens,
        default_password_policy: WifiDirectPasswordPolicy::FixedOnce,
        default_password_hint: Some("00000000"),
        fallback_ip: None,
        tcp_port: NETWORK_PRINT_PORT,
    }
}

pub(super) const fn wifi_direct_formula(
    ssid_model_tokens: &'static [&'static str],
    password_prefix: &'static str,
) -> WifiDirectIdentifier {
    WifiDirectIdentifier {
        protocol: WifiDirectProtocol::BrotherSnmpTcp9100,
        ssid_prefixes: TDRJ_DIRECT_PREFIXES,
        ssid_model_tokens,
        default_password_policy: WifiDirectPasswordPolicy::BrotherPrefixSerial5Once,
        default_password_hint: Some(password_prefix),
        fallback_ip: None,
        tcp_port: NETWORK_PRINT_PORT,
    }
}

pub(super) const fn wifi_direct_user_required(
    ssid_model_tokens: &'static [&'static str],
) -> WifiDirectIdentifier {
    WifiDirectIdentifier {
        protocol: WifiDirectProtocol::BrotherSnmpTcp9100,
        ssid_prefixes: TDRJ_DIRECT_PREFIXES,
        ssid_model_tokens,
        default_password_policy: WifiDirectPasswordPolicy::UserRequired,
        default_password_hint: None,
        fallback_ip: None,
        tcp_port: NETWORK_PRINT_PORT,
    }
}

pub(super) const fn with_wifi_direct(
    mut model: TdRjModel,
    wifi_direct: WifiDirectIdentifier,
) -> TdRjModel {
    model.identifiers.wifi_direct = Some(wifi_direct);
    model
}

pub(super) const fn ids(
    pid: Option<u16>,
    connections: Connections,
    optional: OptionalConnections,
) -> TdRjIdentifiers {
    TdRjIdentifiers {
        usb: BrotherUsbIdentifier {
            vid: BROTHER_USB_VID,
            pid,
        },
        bluetooth_classic: if connections.bluetooth_classic || optional.bluetooth_module {
            Some(BT_CLASSIC_SPP)
        } else {
            None
        },
        ble: if connections.ble {
            Some(BLE_GROUP_A)
        } else {
            None
        },
        mdns_service: if connections.lan || connections.wifi || optional.wired_lan_cradle {
            Some(MDNS_PDL_SERVICE)
        } else {
            None
        },
        wifi_direct: None,
    }
}

/// Confirmed regional / factory-installed-cutter aliases that share exact status codes and
/// protocol parameters with their base model.
pub const ALIASES: &[TdRjAlias] = &[
    TdRjAlias {
        short_name: "TD-2020A",
        display_name: "Brother TD-2020A",
        base_model: "TD-2020",
        family: TdRjFamily::TdG2000,
        series_code: 0x35,
        model_code: 0x33,
        reference: "ESC/P Command Reference RJ / TD Series v3.05 p.107",
    },
    TdRjAlias {
        short_name: "TD-4420DNFC",
        display_name: "Brother TD-4420DNFC",
        base_model: "TD-4420DN",
        family: TdRjFamily::TdGModern,
        series_code: 0x35,
        model_code: 0x38,
        reference: "Raster Command Reference TD-4410D..TD-4555DNWBF v1.03 p.31, p.37",
    },
    TdRjAlias {
        short_name: "TD-4550DNWBFC",
        display_name: "Brother TD-4550DNWBFC",
        base_model: "TD-4550DNWB",
        family: TdRjFamily::TdGModern,
        series_code: 0x35,
        model_code: 0x42,
        reference: "Raster Command Reference TD-4410D..TD-4555DNWBF v1.03 p.31, p.37",
    },
];

/// Returns all 61 Brother TD / RJ models across `td-g-2000`, `td-g-4000`, `td-g-modern`, and `rj-g`.
pub fn all_models() -> &'static [TdRjModel] {
    static ALL: OnceLock<Vec<TdRjModel>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut list = Vec::with_capacity(
            TD2000_MODELS.len() + TD4000_MODELS.len() + TD_MODERN_MODELS.len() + RJ_MODELS.len(),
        );
        list.extend_from_slice(TD2000_MODELS);
        list.extend_from_slice(TD4000_MODELS);
        list.extend_from_slice(TD_MODERN_MODELS);
        list.extend_from_slice(RJ_MODELS);
        list
    })
}

pub fn all_aliases() -> &'static [TdRjAlias] {
    ALIASES
}

fn strip_brother_prefix(name: &str) -> &str {
    let trimmed = name.trim();
    if trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Brother"))
        && trimmed.len() > 7
    {
        trimmed[7..].trim_start()
    } else {
        trimmed
    }
}

/// Finds a confirmed regional alias by short or display name.
pub fn find_alias(name: &str) -> Option<&'static TdRjAlias> {
    let bare = strip_brother_prefix(name);
    ALIASES
        .iter()
        .find(|alias| alias.short_name.eq_ignore_ascii_case(bare))
}

/// Looks up a TD / RJ model by short name, display name (with `Brother ` prefix), or confirmed
/// alias name.
pub fn find_model(name: &str) -> Option<&'static TdRjModel> {
    let bare = strip_brother_prefix(name);
    if let Some(model) = all_models()
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(bare))
    {
        return Some(model);
    }
    let alias = find_alias(bare)?;
    all_models()
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(alias.base_model))
}

/// Looks up a TD / RJ model by `(series_code, model_code)` from bytes 3 and 4 of the 32-byte
/// status block.
pub fn find_by_status_code(series_code: u8, model_code: u8) -> Option<&'static TdRjModel> {
    all_models()
        .iter()
        .find(|m| m.series_code == series_code && m.model_code == model_code)
}
