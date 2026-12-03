//! Model catalog, transport/discovery identifiers, and CZ roll table for Brother VC-500W.
//!
//! All connection capabilities, discovery filters, roll widths, and print limits follow official
//! application behavior. No real device has been tested yet; integration into the platform model
//! table should mark this model as `Official`.
use crate::models::{
    AgentIdentifiers, Connections, UsbIdentifier, WifiDirectIdentifier, WifiDirectPasswordPolicy,
    WifiDirectProtocol,
};
use serde::{Deserialize, Serialize};

/// Official Brother USB Vendor ID for VC-500W.
pub const VC500W_USB_VID: u16 = 0x04F9;
/// Official Brother USB Product ID for VC-500W.
pub const VC500W_USB_PID: u16 = 0x20B0;

/// Default raw TCP port used for all official network operations (config, status, print).
pub const VC500W_TCP_PORT: u16 = 9100;
/// Official mDNS service type browsed on LAN to discover VC-500W printers.
pub const VC500W_MDNS_SERVICE: &str = "_ipp._tcp.local.";
/// Case-insensitive substring matched against mDNS server and service names.
pub const VC500W_MDNS_NAME_FILTER: &str = "vc-500w";
/// Official LAN mDNS discovery timeout in milliseconds (60 s).
pub const VC500W_MDNS_TIMEOUT_MS: u64 = 60_000;
/// Case-insensitive SSID substring matched in Wireless Direct (open AP) mode.
pub const VC500W_WIRELESS_DIRECT_SSID_FILTER: &str = "Brother VC-500W";
/// Fixed IPv4 address used by the printer in Wireless Direct mode.
pub const VC500W_WIRELESS_DIRECT_IP: &str = "192.168.0.1";
/// Maximum printable label length enforced by the official application, in inches.
pub const VC500W_MAX_LENGTH_INCHES: f32 = 17.0;
/// Maximum printable label length in millimetres (`17.0 in * 25.4 mm/in`).
pub const VC500W_MAX_LENGTH_MM: f64 = 431.8;
/// Minimum copies per print job exposed by the official application.
pub const VC500W_MIN_COPIES: u8 = 1;
/// Maximum copies per print job exposed by the official application.
pub const VC500W_MAX_COPIES: u8 = 99;
/// Minimum adjustment step for brightness and R/G/B color balance (`-3` maps to `-0.5`).
pub const VC500W_MIN_ADJUSTMENT_STEP: i8 = -3;
/// Maximum adjustment step for brightness and R/G/B color balance (`+3` maps to `+0.5`).
pub const VC500W_MAX_ADJUSTMENT_STEP: i8 = 3;
/// Divisor mapping UI adjustment steps `-3..=+3` to wire values `-0.5..=+0.5`.
pub const VC500W_ADJUSTMENT_DIVISOR: f32 = 6.0;
/// Low-media warning threshold on `/status.xml` `<remain>` in inches (soft warning only).
pub const VC500W_LOW_MEDIA_WARNING_INCHES: f32 = 1.0;

/// Discovery and network transport metadata specific to VC-500W that supplements
/// [`crate::models::AgentIdentifiers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Vc500wDiscoveryMeta {
    /// Raw TCP port carrying XML control frames and raw RGB payloads.
    pub tcp_port: u16,
    /// Only mDNS service type browsed by the official application.
    pub mdns_service: &'static str,
    /// Case-insensitive substring matched against mDNS service/host names (IPv4 only).
    pub mdns_name_filter: &'static str,
    /// LAN mDNS browse timeout in milliseconds.
    pub mdns_timeout_ms: u64,
    /// Case-insensitive SSID substring for Wireless Direct open access points.
    pub wireless_direct_ssid_filter: &'static str,
    /// Fixed device IPv4 address when connected in Wireless Direct mode.
    pub wireless_direct_ip: &'static str,
    /// Embedded Web Server URL template shown when IP is reachable but TCP 9100 is disabled.
    pub ews_port_enable_url_template: &'static str,
    /// Whether the official application uses SNMP for discovery or status.
    pub uses_snmp: bool,
    /// Whether the official application sends HTTP/IPP requests on port 631.
    pub uses_ipp_http: bool,
    /// Whether the official application uses UDP broadcast discovery.
    pub uses_udp_broadcast: bool,
}

/// Feature boundaries open vs. intentionally closed based on official application behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Vc500wCapabilities {
    /// Full-color 24-bit raw RGB (`rawrgb`) transfer over TCP 9100.
    pub raw_rgb: bool,
    /// Vivid (`vivid`) and Standard/High-speed (`color`) print modes.
    pub color_modes: bool,
    /// Monochrome (`bw`) print mode (kept closed: never emitted by official UI).
    pub monochrome_mode: bool,
    /// Automatic full cut (`full`) and manual swipe-to-cut (`half`).
    pub cut_full_and_half: bool,
    /// `none` and `default` cut modes (kept closed: never emitted by official UI).
    pub cut_none_and_default: bool,
    /// Brightness and R/G/B color balance steps `-3..=+3`.
    pub color_adjustments: bool,
    /// JPEG + `autofit=1` payload branch (kept closed: never emitted by official app).
    pub jpeg_autofit: bool,
    /// Standalone feed, cut, clean, or calibration commands (absent in official app).
    pub standalone_maintenance_commands: bool,
    /// Client-side collated copy expansion (`1..=99`; wire protocol has no `<copies>` tag).
    pub client_side_copies: bool,
    /// Wire cancel command (absent in official app; cancel is client-side only).
    pub wire_cancel_command: bool,
}

/// Physical and protocol geometry specification for one Brother CZ ZINK continuous roll.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vc500wRoll {
    /// Official CZ cartridge model code (e.g. `"CZ-1004"`).
    pub part_number: &'static str,
    /// Exact `<cassette_type>` string reported by `/config.xml`.
    pub cassette_type: &'static str,
    /// Nominal roll width in millimetres (`9`, `12`, `19`, `25`, `50`).
    pub nominal_width_mm: u8,
    /// Physical roll width in millimetres (`25 mm` roll is `25.4 mm` / `1"`).
    pub physical_width_mm: f64,
    /// Exact inch width used by the official pixel-geometry formula.
    pub inch_value: f32,
    /// Per-side horizontal overprint margin in inches (`0.02"` for 9–25 mm; `0.0"` for 50 mm).
    pub overprint_margin_each_side_in: f32,
    /// When `inch_value > 1.0`, the official formula clamps the effective print width to `2.0"`.
    pub clamp_width_inches: Option<f32>,
    /// Minimum label length in millimetres from official roll metadata.
    pub min_length_mm: f64,
    /// Maximum label length in millimetres (`431.8 mm` / `17.0"`).
    pub max_length_mm: f64,
    /// Official editor media identifier (`262..=266`).
    pub editor_media_id: u16,
    /// Nominal editor pixel width at 313 dpi (for layout metadata only; wire width is dynamic).
    pub editor_313dpi_width_px: u32,
}

impl Vc500wRoll {
    /// Human-readable Chinese roll label for status summaries.
    pub fn display_name(&self) -> String {
        format!("{} mm 彩色连续卷", self.nominal_width_mm)
    }

    /// Effective print width in inches after applying the official overprint margin / 50 mm clamp.
    pub const fn effective_width_inches(&self) -> f32 {
        match self.clamp_width_inches {
            Some(clamped) => clamped,
            None => self.inch_value + 2.0 * self.overprint_margin_each_side_in,
        }
    }
}

/// All 5 supported Brother CZ continuous ZINK label rolls, ordered by width.
pub const ROLLS: [Vc500wRoll; 5] = [
    Vc500wRoll {
        part_number: "CZ-1001",
        cassette_type: "3/8",
        nominal_width_mm: 9,
        physical_width_mm: 9.0,
        inch_value: 0.375,
        overprint_margin_each_side_in: 0.02,
        clamp_width_inches: None,
        min_length_mm: 16.0,
        max_length_mm: VC500W_MAX_LENGTH_MM,
        editor_media_id: 262,
        editor_313dpi_width_px: 118,
    },
    Vc500wRoll {
        part_number: "CZ-1002",
        cassette_type: "1/2",
        nominal_width_mm: 12,
        physical_width_mm: 12.0,
        inch_value: 0.5,
        overprint_margin_each_side_in: 0.02,
        clamp_width_inches: None,
        min_length_mm: 16.0,
        max_length_mm: VC500W_MAX_LENGTH_MM,
        editor_media_id: 263,
        editor_313dpi_width_px: 156,
    },
    Vc500wRoll {
        part_number: "CZ-1003",
        cassette_type: "3/4",
        nominal_width_mm: 19,
        physical_width_mm: 19.0,
        inch_value: 0.75,
        overprint_margin_each_side_in: 0.02,
        clamp_width_inches: None,
        min_length_mm: 19.0,
        max_length_mm: VC500W_MAX_LENGTH_MM,
        editor_media_id: 264,
        editor_313dpi_width_px: 234,
    },
    Vc500wRoll {
        part_number: "CZ-1004",
        cassette_type: "1",
        nominal_width_mm: 25,
        physical_width_mm: 25.4,
        inch_value: 1.0,
        overprint_margin_each_side_in: 0.02,
        clamp_width_inches: None,
        min_length_mm: 25.4,
        max_length_mm: VC500W_MAX_LENGTH_MM,
        editor_media_id: 265,
        editor_313dpi_width_px: 313,
    },
    Vc500wRoll {
        part_number: "CZ-1005",
        cassette_type: "2",
        nominal_width_mm: 50,
        physical_width_mm: 50.0,
        inch_value: 1.968_504,
        overprint_margin_each_side_in: 0.0,
        clamp_width_inches: Some(2.0),
        min_length_mm: 50.0,
        max_length_mm: VC500W_MAX_LENGTH_MM,
        editor_media_id: 266,
        editor_313dpi_width_px: 616,
    },
];

/// Supported nominal roll widths in millimetres.
pub const ROLL_WIDTHS_MM: [u8; 5] = [9, 12, 19, 25, 50];

/// Complete static specification of the Brother VC-500W full-color ZINK printer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Vc500wModel {
    pub manufacturer: &'static str,
    pub name: &'static str,
    pub display_name: &'static str,
    pub default_width_mm: u8,
    pub max_copies: u8,
    pub max_length_inches: f32,
    pub max_length_mm: f64,
    pub connections: Connections,
    pub agent_identifiers: AgentIdentifiers,
    pub discovery: Vc500wDiscoveryMeta,
    pub capabilities: Vc500wCapabilities,
    pub rolls: &'static [Vc500wRoll],
}

/// Static profile for Brother VC-500W.
///
/// Built-in interfaces are Wi-Fi and USB 2.0 Full Speed (`VID 0x04F9`, `PID 0x20B0`), both
/// carrying the same XML control + raw RGB protocol per official software behavior.
pub const VC_500W: Vc500wModel = Vc500wModel {
    manufacturer: "Brother",
    name: "VC-500W",
    display_name: "Brother VC-500W",
    default_width_mm: 50,
    max_copies: VC500W_MAX_COPIES,
    max_length_inches: VC500W_MAX_LENGTH_INCHES,
    max_length_mm: VC500W_MAX_LENGTH_MM,
    connections: Connections {
        lan: false,
        wifi: true,
        usb: true,
        bluetooth_classic: false,
        ble: false,
    },
    agent_identifiers: AgentIdentifiers {
        usb: Some(UsbIdentifier {
            vid: VC500W_USB_VID,
            pid: VC500W_USB_PID,
            device_id_model: "VC-500W",
            hardware_id: Some("USBPRINT\\BrotherVC-500W0385"),
        }),
        bluetooth_classic: None,
        ble: None,
        mdns_service: Some(VC500W_MDNS_SERVICE),
        wifi_direct: Some(WifiDirectIdentifier {
            protocol: WifiDirectProtocol::BrotherVc500wTcp9100,
            ssid_prefixes: &[VC500W_WIRELESS_DIRECT_SSID_FILTER, "DIRECT-"],
            ssid_model_tokens: &[VC500W_WIRELESS_DIRECT_SSID_FILTER],
            default_password_policy: WifiDirectPasswordPolicy::Open,
            default_password_hint: None,
            fallback_ip: Some([192, 168, 0, 1]),
            tcp_port: VC500W_TCP_PORT,
        }),
    },
    discovery: Vc500wDiscoveryMeta {
        tcp_port: VC500W_TCP_PORT,
        mdns_service: VC500W_MDNS_SERVICE,
        mdns_name_filter: VC500W_MDNS_NAME_FILTER,
        mdns_timeout_ms: VC500W_MDNS_TIMEOUT_MS,
        wireless_direct_ssid_filter: VC500W_WIRELESS_DIRECT_SSID_FILTER,
        wireless_direct_ip: VC500W_WIRELESS_DIRECT_IP,
        ews_port_enable_url_template: "https://{ip}",
        uses_snmp: false,
        uses_ipp_http: false,
        uses_udp_broadcast: false,
    },
    capabilities: Vc500wCapabilities {
        raw_rgb: true,
        color_modes: true,
        monochrome_mode: false,
        cut_full_and_half: true,
        cut_none_and_default: false,
        color_adjustments: true,
        jpeg_autofit: false,
        standalone_maintenance_commands: false,
        client_side_copies: true,
        wire_cancel_command: false,
    },
    rolls: &ROLLS,
};

/// Looks up a supported CZ roll by the exact `<cassette_type>` token reported by `/config.xml`
/// (`"3/8"`, `"1/2"`, `"3/4"`, `"1"`, `"2"`).
pub fn find_roll_by_cassette_type(cassette_type: &str) -> Option<&'static Vc500wRoll> {
    let trimmed = cassette_type.trim();
    ROLLS.iter().find(|roll| roll.cassette_type == trimmed)
}

/// Looks up a supported CZ roll by its nominal millimetre width (`9`, `12`, `19`, `25`, `50`).
pub fn find_roll_by_width_mm(width_mm: u8) -> Option<&'static Vc500wRoll> {
    ROLLS.iter().find(|roll| roll.nominal_width_mm == width_mm)
}

/// Looks up a supported CZ roll by its official editor media ID (`262..=266`).
pub fn find_roll_by_media_id(media_id: u16) -> Option<&'static Vc500wRoll> {
    ROLLS.iter().find(|roll| roll.editor_media_id == media_id)
}

/// Returns whether a mDNS service name or host name matches the official VC-500W discovery rule
/// (ASCII case-insensitive containment of `"vc-500w"`).
pub fn matches_mdns_name(name_or_server: &str) -> bool {
    name_or_server
        .to_ascii_lowercase()
        .contains(VC500W_MDNS_NAME_FILTER)
}

/// Returns whether a Wi-Fi SSID matches the official Wireless Direct AP discovery rule
/// (ASCII case-insensitive containment of `"Brother VC-500W"`).
pub fn matches_wireless_direct_ssid(ssid: &str) -> bool {
    ssid.to_ascii_lowercase()
        .contains(&VC500W_WIRELESS_DIRECT_SSID_FILTER.to_ascii_lowercase())
}

/// Builds the official display label from the device serial number: `"Brother VC-500W XXXX"`
/// using the last 4 characters when non-empty, or `"Brother VC-500W"` otherwise.
pub fn display_name_for_serial(serial_number: &str) -> String {
    let trimmed = serial_number.trim();
    if trimmed.is_empty() {
        return VC_500W.display_name.to_owned();
    }
    let char_count = trimmed.chars().count();
    let suffix: String = trimmed.chars().skip(char_count.saturating_sub(4)).collect();
    format!("{} {}", VC_500W.display_name, suffix)
}

/// Checks whether a reported model string refers to VC-500W (with or without `"Brother "` prefix).
pub fn matches_model_name(reported: &str) -> bool {
    let trimmed = reported.trim();
    let bare = trimmed
        .get(..VC_500W.manufacturer.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(VC_500W.manufacturer))
        .map_or(trimmed, |_| {
            trimmed[VC_500W.manufacturer.len()..].trim_start()
        });
    bare.eq_ignore_ascii_case(VC_500W.name)
}
