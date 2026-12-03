//! Shared physical connection flags and local-agent recognition identifiers across manufacturers.
//!
//! All existing Epson identifier structs (`Connections`, `UsbIdentifier`,
//! `BluetoothClassicIdentifier`, `BleIdentifier`, `AgentIdentifiers`) live here and are re-exported
//! from `crate::models::` and `crate::models::epson::` without breaking field layouts.
use serde::Serialize;

/// Physical connection interfaces built into a printer model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Connections {
    pub lan: bool,
    pub wifi: bool,
    pub usb: bool,
    pub bluetooth_classic: bool,
    pub ble: bool,
}

impl Connections {
    pub const fn has_network(&self) -> bool {
        self.lan || self.wifi
    }
}

/// USB recognition identifiers for Epson models (single confirmed PID and IEEE-1284 model string).
/// All Epson-branded LabelWorks USB printers share VID `0x04B8` / PID `0x0705`, so agents must
/// disambiguate them via the IEEE-1284 `GET_DEVICE_ID` model string (`device_id_model`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct UsbIdentifier {
    pub vid: u16,
    pub pid: u16,
    pub device_id_model: &'static str,
    pub hardware_id: Option<&'static str>,
}

/// Bluetooth Classic SPP/RFCOMM recognition identifiers shared across manufacturers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BluetoothClassicIdentifier {
    pub spp_uuid: &'static str,
    pub name_filters: &'static [&'static str],
    pub status_command: &'static str,
}

/// Bluetooth Low Energy GATT (Dialog SPS / DSPS) recognition identifiers for Epson BLE models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BleIdentifier {
    pub service_uuid: &'static str,
    pub tx_uuid: &'static str,
    pub rx_uuid: &'static str,
    pub flow_control_uuid: &'static str,
    pub cccd_uuid: &'static str,
    pub name_filter: &'static str,
    pub speed_type: u8,
}

/// Documented factory default passphrase policy for a printer's built-in Wi-Fi Direct / SoftAP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiDirectPasswordPolicy {
    /// Open AP, no passphrase required (Brother VC-500W).
    Open,
    /// Documented factory fixed passphrase (tried at most once before asking the user).
    FixedOnce,
    /// Documented Brother formula `<prefix3><ssid[7..12]>` (tried at most once on `DIRECT-xxxxx_`).
    BrotherPrefixSerial5Once,
    /// Per-unit random password printed on the device; user must enter explicitly.
    UserRequired,
}

/// Wire network protocol family spoken after joining a printer's SoftAP over Wi-Fi Direct.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiDirectProtocol {
    BrotherSnmpTcp9100,
    BrotherQl2SnmpTcp9100,
    BrotherVc500wTcp9100,
    EpsonTprtTcp9100,
}

/// Wi-Fi Direct / SoftAP recognition and default-credential metadata for one printer model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WifiDirectIdentifier {
    pub protocol: WifiDirectProtocol,
    pub ssid_prefixes: &'static [&'static str],
    pub ssid_model_tokens: &'static [&'static str],
    pub default_password_policy: WifiDirectPasswordPolicy,
    pub default_password_hint: Option<&'static str>,
    /// Optional documented fixed fallback IPv4 octets (Brother VC-500W).
    pub fallback_ip: Option<[u8; 4]>,
    pub tcp_port: u16,
}

/// Connection-independent recognition identifiers used by discovery or a future local agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AgentIdentifiers {
    pub usb: Option<UsbIdentifier>,
    pub bluetooth_classic: Option<BluetoothClassicIdentifier>,
    pub ble: Option<BleIdentifier>,
    pub mdns_service: Option<&'static str>,
    pub wifi_direct: Option<WifiDirectIdentifier>,
}

/// USB recognition identifiers for Epson and K-Sun models.
///
/// Epson-branded LabelWorks USB printers share VID `0x04B8` with official driver PIDs `0x0705`
/// and `0x0704`, so local agents match either PID in `pids` and disambiguate models via the
/// IEEE-1284 `GET_DEVICE_ID` model string (`device_id_model`). `pid` retains the primary PID
/// (`0x0705` for Epson) for backward-compatible JSON consumers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EpsonUsbIdentifier {
    pub vid: u16,
    pub pid: u16,
    pub pids: &'static [u16],
    pub device_id_model: &'static str,
    pub hardware_id: Option<&'static str>,
}

impl EpsonUsbIdentifier {
    /// Returns whether a discovered USB device matches this model's VID and any accepted PID.
    pub fn matches_vid_pid(&self, vid: u16, pid: u16) -> bool {
        self.vid == vid && self.pids.contains(&pid)
    }
}

/// Connection-independent recognition identifiers for Epson LabelWorks models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EpsonAgentIdentifiers {
    pub usb: Option<EpsonUsbIdentifier>,
    pub bluetooth_classic: Option<BluetoothClassicIdentifier>,
    pub ble: Option<BleIdentifier>,
    pub mdns_service: Option<&'static str>,
    pub wifi_direct: Option<WifiDirectIdentifier>,
}

/// USB recognition identifiers for Brother models, where normal Printer-Class PIDs may be absent
/// (unconfirmed in official sources), single, or multiple. Editor Lite / Mass Storage PIDs are
/// kept strictly separate from `pids` and never mixed into normal printer PIDs; IEEE-1284 `MDL:`
/// is recorded only when confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherUsbIdentifier {
    pub vid: u16,
    pub pids: &'static [u16],
    pub editor_lite_pids: &'static [u16],
    pub device_id_model: Option<&'static str>,
    pub pid_conflict_note: Option<&'static str>,
}

/// Status-block identity bytes for a Brother printer (`byte 3` series code and `byte 4` model code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherStatusIdentifier {
    pub series_code: u8,
    pub model_code: u8,
}

/// Bluetooth Classic SPP/RFCOMM recognition identifiers for Brother models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherBluetoothClassicIdentifier {
    pub spp_uuid: &'static str,
    /// Whether official apps connect using insecure RFCOMM (no SSP MITM prompt) rather than secure RFCOMM.
    pub insecure_rfcomm: bool,
    pub name_filters: &'static [&'static str],
    pub status_command: &'static str,
}

/// Bluetooth Low Energy GATT identifiers for Brother BLE models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherBleIdentifier {
    pub service_uuid: &'static str,
    /// Write-with-response characteristic (also used for single-byte `0x00` force-pairing).
    pub tx_uuid: &'static str,
    /// Read characteristic (polling fallback).
    pub rx_uuid: &'static str,
    /// Write-without-response + burst ACK Notify characteristic, when supported.
    pub write_notify_uuid: Option<&'static str>,
    /// Dedicated Notify characteristic for asynchronous status frames, when supported.
    pub notify_uuid: Option<&'static str>,
    /// Client Characteristic Configuration Descriptor UUID for enabling notifications.
    pub cccd_uuid: Option<&'static str>,
    /// Preferred ATT MTU negotiated after connect (falls back to 23 bytes).
    pub mtu_request: Option<u16>,
    /// Advertised local-name matching pattern used during discovery.
    pub local_name_pattern: Option<&'static str>,
}

/// Connection-independent recognition identifiers for Brother models (network and local agent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BrotherAgentIdentifiers {
    pub usb: Option<BrotherUsbIdentifier>,
    pub status: BrotherStatusIdentifier,
    pub bluetooth_classic: Option<BrotherBluetoothClassicIdentifier>,
    pub ble: Option<BrotherBleIdentifier>,
    pub snmp_status_oid: Option<&'static str>,
    pub wifi_direct: Option<WifiDirectIdentifier>,
}
