//! Epson LabelWorks (and K-Sun regional alias) model data, hardware groups, connections and
//! connection-independent recognition identifiers for future local-agent transports.
//!
//! Regional aliases of the same hardware share one `EpsonHardware` table; only per-model identity,
//! supported tape widths, connection interfaces and recognition identifiers vary per entry.
use super::transport;
use serde::Serialize;
pub use transport::{
    AgentIdentifiers, BleIdentifier, BluetoothClassicIdentifier, Connections,
    EpsonAgentIdentifiers, EpsonUsbIdentifier, UsbIdentifier, WifiDirectIdentifier,
    WifiDirectPasswordPolicy, WifiDirectProtocol,
};

#[path = "epson_catalog.rs"]
mod catalog;
#[path = "epson_hardware.rs"]
mod hardware;
pub use catalog::{ALIASES, MODELS};

/// Protocol sub-family determining which encoder module builds the wire stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EpsonFamily {
    /// ESC/LW Command Level 4 with 78-byte status (`LW-Z5000`, `LW-Z5010`).
    #[serde(rename = "esclw_l4_78b")]
    L4_78b,
    /// ESC/LW Command Level 3 with 20-byte status (`LW-1000P` family).
    #[serde(rename = "esclw_l3_20b")]
    L3_20b,
    /// ESC/LW USB 20-byte status 360 dpi models (`LW-Z900`, `LW-PX900`): job-level `l([5,5])` and
    /// `s([0])`, page-level `L`/`T` only (no `H`), and `(0x0A, 0x0A)` raster resolution bytes.
    #[serde(rename = "esclw_20b_z900")]
    Usb20bZ900,
    /// ESC/LW Command Level 1 with 8-byte binary (USB) or 64-byte ASCII (Bluetooth Classic) status.
    #[serde(rename = "esclw_l1_8b")]
    L1_8b,
    /// ESC/LW USB 20-byte status models with fixed print speed (`LW-Z700`, `LW-K600` families).
    #[serde(rename = "esclw_20b_nospeed")]
    Usb20bNoSpeed,
    /// ESC/LW Command Level 5 Bluetooth Classic (BT2) and Bluetooth LE models.
    #[serde(rename = "esclw_l5_bt2_ble")]
    L5Bt2Ble,
    /// ESC/LW Command Level 2 wide-format models with 12-byte status (`Pro100` family).
    #[serde(rename = "esclw_l2_pro100_12b")]
    L2Pro100_12b,
}

impl EpsonFamily {
    pub const fn id(self) -> &'static str {
        match self {
            Self::L4_78b => "esclw_l4_78b",
            Self::L3_20b => "esclw_l3_20b",
            Self::Usb20bZ900 => "esclw_20b_z900",
            Self::L1_8b => "esclw_l1_8b",
            Self::Usb20bNoSpeed => "esclw_20b_nospeed",
            Self::L5Bt2Ble => "esclw_l5_bt2_ble",
            Self::L2Pro100_12b => "esclw_l2_pro100_12b",
        }
    }
}

/// Primary binary or ASCII status layout reported by the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EpsonStatusLayout {
    Binary78,
    Binary20,
    Binary22,
    Binary12,
    Binary8,
    AsciiBdcSt,
}

/// Speed selection exposed by the official software for this hardware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EpsonSpeedSupport {
    /// High (0), Low (1) and Middle (2).
    HighLowMedium,
    /// High (0) and Low (1).
    HighLow,
    /// Fixed print speed (no user-selectable speed mode).
    Fixed,
}

/// Shared hardware parameters reused across regional aliases of the same printer.
#[derive(Debug, Clone, Copy)]
pub struct EpsonHardware {
    pub family: EpsonFamily,
    pub resolution_dpi: u16,
    pub status_length: u8,
    pub status_layout: EpsonStatusLayout,
    /// LW-Print SDK command level (1–5), or 0 for USB-only models absent from the mobile SDK.
    pub command_level: u8,
    pub speed_support: EpsonSpeedSupport,
    pub half_cut: bool,
    pub continuous_half_cut: bool,
    pub half_cut_error_detection: bool,
    pub drop_stop: bool,
    pub extended_status: bool,
    pub device_setting_half_cut_depth: bool,
    pub device_setting_power_off: bool,
    pub half_cut_depth_guide: Option<&'static str>,
    /// Resolution bytes `(v, h)` in `1B 2E 00 <v> <h> 01 <h16>` raster lines.
    pub raster_vh: [u8; 2],
    /// Conservative physical head-to-cutter distance in millimetres used when `pre_print_cut` is
    /// disabled to pad the leading blank margin of each native group's first label.
    pub head_to_cutter_mm: f64,
    /// Short Simplified Chinese series description for the UI model table.
    pub series_label: &'static str,
}

/// What an Epson LabelWorks model reports and accepts, combining its shared hardware parameters
/// with per-model tape widths, connections and recognition identifiers.
#[derive(Debug, Clone)]
pub struct Epson {
    pub resolution_dpi: u16,
    /// Bytes of the primary binary status payload (8, 12, 20, 22 or 78).
    pub status_length: u8,
    /// SDK "Command Level" (1–5), or 0 when absent from the mobile SDK.
    pub command_level: u8,
    /// Printable dots across the tape for each tape width in millimetres.
    pub printable_dots: &'static [(u8, u16)],
    /// Value 2 of the page command `s`. Without it the model has no middle speed.
    pub middle_speed: bool,
    /// Page command `X`.
    pub continuous_half_cut: bool,
    /// Job command `v` ("半切异常（全切检测）"), supported on LW-Z5000 and LW-Z5010.
    pub half_cut_error_detection: bool,
    /// Job command `Y` ("智能感应裁切" / Drop stop), supported on LW-Z5000 and LW-Z5010.
    pub drop_stop: bool,
    /// The status carries the full 78-byte cartridge option, switch and warning bytes (`T8O`, `TS`,
    /// `WA`, `BR`, `TWS`), so cut prohibitions and suggested settings of the loaded tape are readable.
    pub extended_status: bool,
    /// Persistent device setting `0x1011` ("半切深度设定", 0..=6 -> UI 1–7).
    pub device_setting_half_cut_depth: bool,
    /// Persistent device setting `0x1009` ("自动关机", 0..=3).
    pub device_setting_power_off: bool,
    /// Where the official guide explains adjusting the half-cut depth the device stores.
    pub half_cut_depth_guide: Option<&'static str>,
    pub family: EpsonFamily,
    pub hardware_group: &'static str,
    pub status_layout: EpsonStatusLayout,
    pub speed_support: EpsonSpeedSupport,
    /// Whether the model's hardware and official software support half-cutting.
    pub half_cut: bool,
    /// Resolution bytes `(v, h)` in `1B 2E 00 <v> <h> 01 <h16>` raster lines.
    pub raster_vh: [u8; 2],
    /// Conservative physical head-to-cutter distance in millimetres (auto-rewind models 5.0 mm;
    /// standard models 10.0 mm per official FAQ guidance).
    pub head_to_cutter_mm: f64,
    pub series_label: &'static str,
    pub connections: Connections,
    pub agent_identifiers: EpsonAgentIdentifiers,
}

impl Epson {
    pub fn printable_height(&self, width_mm: u8) -> Option<u32> {
        self.printable_dots
            .iter()
            .find(|(width, _)| *width == width_mm)
            .map(|(_, dots)| u32::from(*dots))
    }

    /// Minimum leading blank columns (in feed dots) covering the head-to-cutter distance so the
    /// firmware skips its pre-print leading-tape cut when `pre_print_cut` is turned off.
    pub fn head_to_cutter_dots(&self) -> u32 {
        (self.head_to_cutter_mm * f64::from(self.resolution_dpi) / 25.4).ceil() as u32
    }

    pub const fn supports_device_settings(&self) -> bool {
        self.device_setting_half_cut_depth || self.device_setting_power_off
    }

    /// Whether the model's primary status layout carries the `TO` width-confirmation byte
    /// (directly in 20/78-byte status, or unpacked from byte `[8]` bit `0x40` in 22-byte status).
    pub const fn status_has_to(&self) -> bool {
        matches!(
            self.status_layout,
            EpsonStatusLayout::Binary78 | EpsonStatusLayout::Binary20 | EpsonStatusLayout::Binary22
        )
    }

    /// Whether the model's status carries `TS` cartridge switch flags (`0x20` magnetic, `0x10` big roll).
    pub const fn status_has_ts(&self) -> bool {
        self.extended_status || matches!(self.status_layout, EpsonStatusLayout::Binary22)
    }

    /// Whether the model's status carries `T8O` safety prohibition bits (`0x20` no full cut, `0x80` unreadable).
    pub const fn status_has_t8o_safety(&self) -> bool {
        self.extended_status || matches!(self.status_layout, EpsonStatusLayout::Binary22)
    }

    pub const fn supports_low_speed(&self) -> bool {
        matches!(
            self.speed_support,
            EpsonSpeedSupport::HighLowMedium | EpsonSpeedSupport::HighLow
        )
    }

    pub(super) const fn from_hardware(
        hw: EpsonHardware,
        hardware_group: &'static str,
        printable_dots: &'static [(u8, u16)],
        connections: Connections,
        agent_identifiers: EpsonAgentIdentifiers,
    ) -> Self {
        Self {
            resolution_dpi: hw.resolution_dpi,
            status_length: hw.status_length,
            command_level: hw.command_level,
            printable_dots,
            middle_speed: matches!(hw.speed_support, EpsonSpeedSupport::HighLowMedium),
            continuous_half_cut: hw.continuous_half_cut,
            half_cut_error_detection: hw.half_cut_error_detection,
            drop_stop: hw.drop_stop,
            extended_status: hw.extended_status,
            device_setting_half_cut_depth: hw.device_setting_half_cut_depth,
            device_setting_power_off: hw.device_setting_power_off,
            half_cut_depth_guide: hw.half_cut_depth_guide,
            family: hw.family,
            hardware_group,
            status_layout: hw.status_layout,
            speed_support: hw.speed_support,
            half_cut: hw.half_cut,
            raster_vh: hw.raster_vh,
            head_to_cutter_mm: hw.head_to_cutter_mm,
            series_label: hw.series_label,
            connections,
            agent_identifiers,
        }
    }
}

pub const LW_Z5000_SERIES_HALF_CUT_DEPTH: Option<&str> =
    Some("https://download.epson.com.sg/LW/LW-Z5000_Z5010_ug_en_02.pdf#page=35");
