//! Parameter types, constants, and lookup helpers for Brother Series 0x43 FBPL printers
//! (TD-4T, TJ, and RJ-x035B / x055WB; 23 models total).
//!
//! All values come strictly from:
//! - Brother FBPL Command Reference (Version 14): Supported Printers (p. 4), SPEED (p. 13),
//!   DENSITY (p. 14), SET GAP / SET BLINE (p. 202), BT MODE (pp. 257-258), NET THROUGH (p. 271),
//!   Appendix A: Command List by Model (pp. 291-301).
//! - Brother RJ-2035B/2055WB/3035B/3055WB Specification Sheet (Version 02, pp. 2, 4).
//! - Brother List of MPS Related Information (Version 1, 2022-09-30).
//! - Brother Developer Center Command FAQ (BLE Group B GATT UUIDs).

#[path = "brother_fbpl_catalog.rs"]
mod catalog;
pub use catalog::MODELS;

use crate::models::{BluetoothClassicIdentifier, Connections};
use serde::{Deserialize, Serialize};

/// Brother USB vendor ID (`0x04F9`).
pub const BROTHER_USB_VID: u16 = 0x04F9;
/// Series byte shared by all 23 FBPL models (`0x43`).
pub const FBPL_SERIES_CODE: u8 = 0x43;
/// Standard Bluetooth Classic Serial Port Profile (SPP / RFCOMM) UUID.
pub const CLASSIC_SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";

/// Brother BLE Group B GATT Service UUID (Brother Developer Center Command FAQ).
pub const BLE_GROUP_B_SERVICE_UUID: &str = "49535343-FE7D-4AE5-8FA9-9FAFD205E455";
/// Brother BLE Group B GATT Characteristic UUID: From Printer Data (Notify / Read).
pub const BLE_GROUP_B_FROM_PRINTER_UUID: &str = "49535343-1E4D-4BD9-BA61-23C647249616";
/// Brother BLE Group B GATT Characteristic UUID: To Printer Data (Write).
pub const BLE_GROUP_B_TO_PRINTER_UUID: &str = "49535343-8841-43F4-A8D4-ECBE34729BB3";

/// FBPL SNMP status OID returning the same single-byte status value as `<ESC>!?`
/// (List of MPS Related Information v1).
pub const SNMP_FBPL_STATUS_OID: &str = "1.3.6.1.4.1.2435.2.6.3.3311.3";
/// FBPL SNMP resettable print distance OID in metres (List of MPS Related Information v1).
pub const SNMP_FBPL_MILEAGE_OID: &str = "1.3.6.1.4.1.2435.2.6.3.3311.1";

/// BLE mode switch command sequence for Wi-Fi+BT models (FBPL Command Reference v14, p. 257).
pub const BLE_SWITCH_WIFI_BT: &[&str] = &[
    "BT MODE \"BT4.0\"",
    "WLAN MODULE SAVECFG",
    "DELAY 30000",
    "INITIALPRINTER",
];
/// BLE mode switch command sequence for RJ-2035B / RJ-3035B (FBPL Command Reference v14, p. 257).
pub const BLE_SWITCH_RJ_BT_ONLY: &[&str] = &["BT MODE BT4.0", "SET BTLINKBACK OFF"];

/// Valid print speed steps defined by FBPL `SPEED` (FBPL Command Reference v14, p. 13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FbplSpeed {
    #[serde(rename = "1")]
    Ips1,
    #[serde(rename = "1.5")]
    Ips1_5,
    #[serde(rename = "2")]
    Ips2,
    #[serde(rename = "3")]
    Ips3,
    #[serde(rename = "4")]
    Ips4,
    #[serde(rename = "5")]
    Ips5,
    #[serde(rename = "6")]
    Ips6,
    #[serde(rename = "7")]
    Ips7,
    #[serde(rename = "8")]
    Ips8,
    #[serde(rename = "9")]
    Ips9,
    #[serde(rename = "10")]
    Ips10,
    #[serde(rename = "11")]
    Ips11,
    #[serde(rename = "12")]
    Ips12,
    #[serde(rename = "13")]
    Ips13,
    #[serde(rename = "14")]
    Ips14,
}

impl FbplSpeed {
    /// Exact ASCII parameter token for FBPL `SPEED <n>`.
    pub const fn as_fbpl_str(self) -> &'static str {
        match self {
            Self::Ips1 => "1",
            Self::Ips1_5 => "1.5",
            Self::Ips2 => "2",
            Self::Ips3 => "3",
            Self::Ips4 => "4",
            Self::Ips5 => "5",
            Self::Ips6 => "6",
            Self::Ips7 => "7",
            Self::Ips8 => "8",
            Self::Ips9 => "9",
            Self::Ips10 => "10",
            Self::Ips11 => "11",
            Self::Ips12 => "12",
            Self::Ips13 => "13",
            Self::Ips14 => "14",
        }
    }

    /// Speed in tenths of an inch per second (for example, `1.5 ips` -> `15`).
    pub const fn tenths_ips(self) -> u16 {
        match self {
            Self::Ips1 => 10,
            Self::Ips1_5 => 15,
            Self::Ips2 => 20,
            Self::Ips3 => 30,
            Self::Ips4 => 40,
            Self::Ips5 => 50,
            Self::Ips6 => 60,
            Self::Ips7 => 70,
            Self::Ips8 => 80,
            Self::Ips9 => 90,
            Self::Ips10 => 100,
            Self::Ips11 => 110,
            Self::Ips12 => 120,
            Self::Ips13 => 130,
            Self::Ips14 => 140,
        }
    }

    /// Parses a speed given in tenths of an inch per second.
    pub const fn from_tenths(tenths: u16) -> Option<Self> {
        match tenths {
            10 => Some(Self::Ips1),
            15 => Some(Self::Ips1_5),
            20 => Some(Self::Ips2),
            30 => Some(Self::Ips3),
            40 => Some(Self::Ips4),
            50 => Some(Self::Ips5),
            60 => Some(Self::Ips6),
            70 => Some(Self::Ips7),
            80 => Some(Self::Ips8),
            90 => Some(Self::Ips9),
            100 => Some(Self::Ips10),
            110 => Some(Self::Ips11),
            120 => Some(Self::Ips12),
            130 => Some(Self::Ips13),
            140 => Some(Self::Ips14),
            _ => None,
        }
    }
}

/// Model group columns in FBPL Command Reference v14 Appendix A (pp. 291-301).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FbplAppendixGroup {
    Td4420Td4520,
    Td4650Td4750,
    RjX035B,
    RjX055WB,
    Tj4005Dn,
    Tj4010To4121,
    Tj4420To4620,
}

/// Hardware options and sensor limits for one FBPL model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FbplHardwareOptions {
    pub direct_thermal: bool,
    pub thermal_transfer: bool,
    /// Optional full cutter (`SET CUTTER` / `CUT`). Prohibited on RFID tags.
    pub optional_cutter: bool,
    /// Optional partial cutter (`SET PARTIAL_CUTTER`, TD-4T series only).
    pub optional_partial_cutter: bool,
    /// Optional self-peeler (`SET PEEL`). Prohibited on RFID tags.
    pub optional_peeler: bool,
    /// Optional internal/external rewinder (`SET REWIND`).
    pub optional_rewind: bool,
    /// Tear-off positioning (`SET TEAR ON/OFF`).
    pub tear_off: bool,
    /// Backfeed control (`SET BACK` / `SET BACK_BEFORE_PRINT`).
    pub backfeed_control: bool,
    /// UHF RFID encoder (`RFID READ` / `RFID WRITE` / `RFIDDETECT`).
    pub rfid: bool,
    /// Standard transmissive gap sensor (RJ-x035B/x055WB Spec Sheet v02, p. 4).
    pub standard_gap_sensor: bool,
    /// Reflective black-mark sensor.
    pub black_mark_sensor: bool,
    /// `SET GAP` emission strength range (`min..=max`, FBPL v14 p. 202).
    pub gap_sensor_range: (u8, u8),
    /// `SET BLINE` emission strength range (`min..=max`, FBPL v14 p. 202).
    pub black_mark_sensor_range: (u8, u8),
}

/// Connection capabilities not represented in `crate::models::Connections`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FbplConnectionExtras {
    pub optional_wifi: bool,
    pub optional_bluetooth: bool,
    pub rs232c: bool,
    pub mfi_iap: bool,
    /// Ethernet and Wi-Fi/Bluetooth cannot be active simultaneously (`NET THROUGH` / `WLAN THROUGH`).
    pub lan_wifi_bt_mutually_exclusive: bool,
    /// Confirmed SNMP status OID (`1.3.6.1.4.1.2435.2.6.3.3311.3`) in MPS Related Information v1.
    pub snmp_status_confirmed: bool,
}

/// USB identification metadata when exact per-model PIDs are unpublished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FbplUsbIdentifier {
    pub vid: u16,
    /// Unpublished in official FBPL manuals; `None` until officially confirmed.
    pub pid: Option<u16>,
    /// Token expected in IEEE-1284 `MDL:` and FBPL `~!T` responses.
    pub model_token: &'static str,
}

/// Brother BLE Group B GATT recognition and mode-switch metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FbplBleIdentifier {
    pub service_uuid: &'static str,
    pub from_printer_uuid: &'static str,
    pub to_printer_uuid: &'static str,
    /// FBPL commands required to switch the module into BLE (`BT4.0`) mode (FBPL v14 p. 257).
    pub switch_to_ble_commands: &'static [&'static str],
    /// Restart delay in seconds specified in FBPL v14 p. 257 after switching BT mode.
    pub restart_wait_secs: u8,
}

/// Recognition identifiers for discovery and future local-agent transports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FbplIdentifiers {
    pub series_code: u8,
    pub model_code: u8,
    pub usb: FbplUsbIdentifier,
    pub bluetooth_classic: Option<BluetoothClassicIdentifier>,
    pub ble: Option<FbplBleIdentifier>,
    /// FBPL command returning the ASCII model name (`~!T`).
    pub identify_command: &'static str,
    pub snmp_status_oid: Option<&'static str>,
    pub snmp_mileage_oid: Option<&'static str>,
}

/// Command support matrix from FBPL Command Reference v14 Appendix A (pp. 291-301).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FbplCommandSupport {
    pub appendix_group: FbplAppendixGroup,
    pub size: bool,
    pub gap: bool,
    pub bline: bool,
    pub autodetect: bool,
    pub offset: bool,
    pub speed: bool,
    pub density: bool,
    pub direction: bool,
    pub reference: bool,
    pub shift: bool,
    pub country: bool,
    pub codepage: bool,
    pub cls: bool,
    pub feed: bool,
    pub backfeed: bool,
    pub formfeed: bool,
    pub home: bool,
    pub print: bool,
    pub cut: bool,
    pub cut_except_rfid: bool,
    pub eoj: bool,
    pub delay: bool,
    pub display: bool,
    pub initialprinter: bool,
    pub menu: bool,
    pub bitmap: bool,
    pub putbmp_1bit_only: bool,
    pub putpcx: bool,
    pub status_immediate_1b: bool,
    pub status_extended_8b: bool,
    pub query_model_tilde_t: bool,
    pub query_mileage: bool,
    pub cancel_all_jobs: bool,
    pub restart_immediate: bool,
    pub pause_resume_immediate: bool,
    pub set_cutter: bool,
    pub set_cutter_except_rfid: bool,
    pub set_partial_cutter: bool,
    pub set_back: bool,
    pub set_back_before_print: bool,
    pub set_peel: bool,
    pub set_peel_except_rfid: bool,
    pub set_rewind: bool,
    pub set_tear: bool,
    pub set_gap_bline_sensitivity: bool,
    pub set_bline_printside_backside: bool,
    pub set_head: bool,
    pub set_ribbon: bool,
    pub set_encoder: bool,
    pub set_ribbonend: bool,
    pub set_response: bool,
    pub set_usbhost: bool,
    pub touchpress: bool,
    pub bt_name: bool,
    pub bt_pincode: bool,
    pub bt_mode: bool,
    pub set_btlinkback: bool,
    pub wlan_config: bool,
    pub wlan_through: bool,
    pub net_config: bool,
    pub net_through: bool,
    pub set_printquality: bool,
    pub set_standbytime: bool,
    pub set_sleeptime: bool,
    pub rfid_commands: bool,
    pub gpio_commands: bool,
}

impl FbplCommandSupport {
    /// Looks up command support by canonical FBPL command name from Appendix A.
    pub fn supports(&self, command: &str) -> Option<bool> {
        match command.trim().to_ascii_uppercase().as_str() {
            "SIZE" => Some(self.size),
            "GAP" => Some(self.gap),
            "BLINE" => Some(self.bline),
            "AUTODETECT" | "GAPDETECT" | "BLINEDETECT" => Some(self.autodetect),
            "OFFSET" => Some(self.offset),
            "SPEED" => Some(self.speed),
            "DENSITY" => Some(self.density),
            "DIRECTION" => Some(self.direction),
            "REFERENCE" => Some(self.reference),
            "SHIFT" => Some(self.shift),
            "COUNTRY" => Some(self.country),
            "CODEPAGE" => Some(self.codepage),
            "CLS" => Some(self.cls),
            "FEED" => Some(self.feed),
            "BACKFEED" => Some(self.backfeed),
            "FORMFEED" => Some(self.formfeed),
            "HOME" => Some(self.home),
            "PRINT" => Some(self.print),
            "CUT" => Some(self.cut),
            "EOJ" => Some(self.eoj),
            "DELAY" => Some(self.delay),
            "DISPLAY" => Some(self.display),
            "INITIALPRINTER" => Some(self.initialprinter),
            "MENU" => Some(self.menu),
            "BITMAP" => Some(self.bitmap),
            "PUTPCX" => Some(self.putpcx),
            "<ESC>!?" | "ESC!?" => Some(self.status_immediate_1b),
            "<ESC>!S" | "ESC!S" => Some(self.status_extended_8b),
            "~!T" => Some(self.query_model_tilde_t),
            "~!@" => Some(self.query_mileage),
            "<ESC>!." | "ESC!." => Some(self.cancel_all_jobs),
            "<ESC>!R" | "ESC!R" => Some(self.restart_immediate),
            "<ESC>!O" | "<ESC>!P" | "ESC!O" | "ESC!P" => Some(self.pause_resume_immediate),
            "SET CUTTER" => Some(self.set_cutter),
            "SET PARTIAL_CUTTER" => Some(self.set_partial_cutter),
            "SET BACK" => Some(self.set_back),
            "SET BACK_BEFORE_PRINT" => Some(self.set_back_before_print),
            "SET PEEL" => Some(self.set_peel),
            "SET REWIND" => Some(self.set_rewind),
            "SET TEAR" | "SET STRIPER" => Some(self.set_tear),
            "SET GAP" | "SET BLINE" => Some(self.set_gap_bline_sensitivity),
            "SET BLINE PRINTSIDE" | "SET BLINE BACKSIDE" => Some(self.set_bline_printside_backside),
            "SET HEAD" => Some(self.set_head),
            "SET RIBBON" => Some(self.set_ribbon),
            "SET ENCODER" => Some(self.set_encoder),
            "SET RIBBONEND" => Some(self.set_ribbonend),
            "SET RESPONSE" => Some(self.set_response),
            "SET USBHOST" => Some(self.set_usbhost),
            "TOUCHPRESS()" => Some(self.touchpress),
            "BTNAME" => Some(self.bt_name),
            "BTPINCODE" => Some(self.bt_pincode),
            "BT MODE" => Some(self.bt_mode),
            "SET BTLINKBACK" => Some(self.set_btlinkback),
            "WLAN SSID" | "WLAN WPA" | "WLAN WEP" | "WLAN DHCP" | "WLAN IP" | "WLAN PORT" => {
                Some(self.wlan_config)
            }
            "WLAN THROUGH" => Some(self.wlan_through),
            "NET DHCP" | "NET IP" | "NET PORT" | "NET NAME" => Some(self.net_config),
            "NET THROUGH" => Some(self.net_through),
            "SET PRINTQUALITY" => Some(self.set_printquality),
            "SET STANDBYTIME" => Some(self.set_standbytime),
            "SET SLEEPTIME" => Some(self.set_sleeptime),
            "RFID READ" | "RFID WRITE" | "RFIDDETECT" => Some(self.rfid_commands),
            "SET GPO" | "SET GPI" => Some(self.gpio_commands),
            _ => None,
        }
    }
}

/// Complete specification for one Brother Series 0x43 FBPL printer model.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct FbplModelSpec {
    /// Canonical model name without manufacturer prefix (for example, `"TD-4420TN"`).
    pub name: &'static str,
    /// Display name with resolution suffix as listed in the specification.
    pub catalog_name: &'static str,
    pub resolution_dpi: u16,
    /// FBPL dot pitch per millimetre (203 dpi -> 8, 300 dpi -> 12, 600 dpi -> 24; FBPL v14 p. 3).
    pub dots_per_mm: u8,
    /// Officially confirmed maximum physical print width in 0.01 mm units, or `None` when the
    /// exact maximum physical print width is marked inferred/unconfirmed in the specification.
    pub max_print_width_001mm: Option<u32>,
    /// Conservative confirmed print width ceiling enforced by the encoder in 0.01 mm units.
    pub confirmed_width_ceiling_001mm: u32,
    pub min_length_001mm: u32,
    pub max_length_001mm: u32,
    pub supported_speeds: &'static [FbplSpeed],
    pub default_speed: FbplSpeed,
    pub density_range: (u8, u8),
    pub default_density: u8,
    pub hardware: FbplHardwareOptions,
    pub connections: Connections,
    pub connection_extras: FbplConnectionExtras,
    pub identifiers: FbplIdentifiers,
    pub commands: FbplCommandSupport,
}

impl FbplModelSpec {
    /// Whether the model supports direct network printing (built-in LAN/Wi-Fi or optional Wi-Fi).
    pub const fn supports_network_transport(&self) -> bool {
        self.connections.has_network() || self.connection_extras.optional_wifi
    }

    /// Maximum printable dots across the print head under the confirmed width ceiling.
    pub const fn confirmed_max_width_dots(&self) -> u32 {
        (self.confirmed_width_ceiling_001mm * self.dots_per_mm as u32) / 100
    }

    /// Converts a length in 0.01 mm units to FBPL integer dots (truncated per FBPL v14 p. 3).
    pub const fn mm_hundredths_to_dots(&self, mm_hundredths: u32) -> u32 {
        (mm_hundredths * self.dots_per_mm as u32) / 100
    }

    /// Whether `speed` is in the official SPEED table for this model.
    pub fn supports_speed(&self, speed: FbplSpeed) -> bool {
        self.supported_speeds.contains(&speed)
    }
}

/// Looks up one of the 23 FBPL models by canonical name (`"TD-4420TN"`),
/// catalog name (`"TD-4420TN (203 dpi)"`), or manufacturer-prefixed string (`"Brother TD-4420TN"`).
pub fn find_model(name: &str) -> Option<&'static FbplModelSpec> {
    let trimmed = name.trim();
    let bare = trimmed
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("Brother"))
        .map_or(trimmed, |_| trimmed[7..].trim_start());
    MODELS.iter().find(|spec| {
        spec.name.eq_ignore_ascii_case(bare) || spec.catalog_name.eq_ignore_ascii_case(bare)
    })
}

/// Identifies an FBPL model from a device-reported string such as `~!T`, SNMP `hrDeviceDescr`,
/// or IEEE-1284 `MDL:`.
pub fn identify_model(reported: &str) -> Option<&'static FbplModelSpec> {
    let normalized = reported.trim();
    if let Some(exact) = find_model(normalized) {
        return Some(exact);
    }
    let upper = normalized.to_ascii_uppercase();
    // Match the longest model token first so `TD-4650TNWBR` wins over `TD-4650TNWB`.
    let mut best: Option<&'static FbplModelSpec> = None;
    for spec in MODELS {
        let token = spec.identifiers.usb.model_token.to_ascii_uppercase();
        if let Some(pos) = upper.find(&token) {
            let before_ok = pos == 0 || !upper.as_bytes()[pos - 1].is_ascii_alphanumeric();
            let after_idx = pos + token.len();
            let after_ok =
                after_idx == upper.len() || !upper.as_bytes()[after_idx].is_ascii_alphanumeric();
            if before_ok && after_ok && best.is_none_or(|prev| prev.name.len() < spec.name.len()) {
                best = Some(spec);
            }
        }
    }
    best
}
