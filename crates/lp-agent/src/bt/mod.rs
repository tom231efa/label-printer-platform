//! Bluetooth Classic (SPP / RFCOMM) transport abstraction and OS-specific backends.
//!
//! Supported operating systems:
//! - Linux: BlueZ D-Bus paired-device enumeration (`zbus`) + kernel `AF_BLUETOOTH` L2CAP SDP
//!   resolution and RFCOMM sockets (`libc`).
//! - Windows: Win32 `BluetoothFindFirstDevice` / `BluetoothEnumerateInstalledServices` + Winsock2
//!   `AF_BTH` RFCOMM sockets (`windows-sys`).
//! - Other platforms: explicit unsupported stub (BLE and macOS are out of scope).

#[cfg(target_os = "linux")]
pub mod linux;
pub mod mock;
pub mod sdp;
pub mod unsupported;
#[cfg(windows)]
pub mod windows;

use crate::channel::{ByteChannel, ChannelError};
use lp_agent_proto::TransportKind;
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

/// Standard Bluetooth Classic Serial Port Profile (SPP) UUID.
pub const SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";

/// Boxed future type for object-safe async Bluetooth Classic backend methods.
pub type BtFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Result alias for Bluetooth Classic backend operations.
pub type BtResult<T> = Result<T, ChannelError>;

/// OS-independent metadata for one local Bluetooth Classic adapter / radio controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtAdapterInfo {
    /// Stable local adapter identifier (for example `hci0` on Linux or `radio-<MAC>` on Windows).
    pub adapter_id: String,
    /// Optional colon-separated local controller MAC address.
    pub address: Option<String>,
    /// Whether the adapter is currently powered / available for connections.
    pub powered: bool,
}

/// OS-independent metadata for one paired Bluetooth Classic device discovered locally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtClassicDeviceSummary {
    /// Stable URI-safe device key: uppercase 12-hex-digit MAC without separators (e.g. `020000AABBCC`).
    pub device_key: String,
    /// Human-readable colon-separated MAC address (e.g. `02:00:00:AA:BB:CC`).
    pub address: String,
    /// Optional local adapter identifier this paired device is bound to (for example `hci0`).
    pub adapter_id: Option<String>,
    /// Paired remote device name (or alias when name is absent).
    pub name: Option<String>,
    /// Whether the host OS currently considers this device paired/bonded.
    pub paired: bool,
    /// Whether an active link currently exists according to OS metadata.
    pub connected: bool,
    /// Whether the Bluetooth Classic Serial Port Profile (`0x1101`) is advertised/installed.
    pub has_spp: bool,
    /// Normalized service UUID strings reported by the OS.
    pub uuids: Vec<String>,
}

/// Per-connection RFCOMM options passed to [`BtClassicBackend::connect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BtConnectOptions {
    /// Use low-security / insecure RFCOMM (required by Brother `PT-P300BT`, `PT-P710BT`, `PT-P715eBT`).
    pub insecure_rfcomm: bool,
    /// Upper bound on SDP resolution + RFCOMM socket connection time.
    pub connect_timeout: Duration,
}

impl Default for BtConnectOptions {
    fn default() -> Self {
        Self {
            insecure_rfcomm: false,
            connect_timeout: Duration::from_secs(8),
        }
    }
}

/// Abstract Bluetooth Classic SPP backend implemented per OS and by [`mock::MockBtClassicBackend`].
pub trait BtClassicBackend: Send + Sync {
    /// Whether this backend can enumerate and open Bluetooth Classic devices on the current OS.
    fn is_supported(&self) -> bool {
        true
    }

    /// Enumerates local Bluetooth Classic adapters / radios present on this host.
    fn enumerate_adapters<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtAdapterInfo>>> {
        Box::pin(async move { Ok(Vec::new()) })
    }

    /// Enumerates currently paired Bluetooth devices without triggering active RF inquiry/scanning.
    fn enumerate_paired<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtClassicDeviceSummary>>>;

    /// Opens an on-demand RFCOMM SPP connection to the paired device identified by `device_key`.
    fn connect<'a>(
        &'a self,
        device_key: &'a str,
        opts: BtConnectOptions,
    ) -> BtFuture<'a, BtResult<Box<dyn ByteChannel>>>;
}

/// Returns the default OS-native Bluetooth Classic backend for the compile target.
pub fn default_bt_classic_backend() -> Arc<dyn BtClassicBackend> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxBtClassicBackend::new())
    }
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsBtClassicBackend::new())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Arc::new(unsupported::UnsupportedBtClassicBackend)
    }
}

/// Returns the physical transports supported by this agent binary on the current OS.
pub fn supported_transports() -> Vec<TransportKind> {
    #[cfg(any(target_os = "linux", windows))]
    {
        vec![
            TransportKind::Usb,
            TransportKind::BtClassic,
            TransportKind::Ble,
        ]
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        vec![TransportKind::Usb]
    }
}

/// Parses a Bluetooth MAC address in `AA:BB:CC:DD:EE:FF`, `AA-BB-CC-DD-EE-FF`, or `AABBCCDDEEFF`
/// format into big-endian display order (`bytes[0]` = OUI MSB, `bytes[5]` = LSB).
pub fn parse_bt_address(raw: &str) -> Option<[u8; 6]> {
    let trimmed = raw.trim();
    let hex_only: String = trimmed
        .chars()
        .filter(|ch| !matches!(ch, ':' | '-'))
        .collect();
    if hex_only.len() != 12 || !hex_only.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 6];
    for (idx, slot) in out.iter_mut().enumerate() {
        let start = idx * 2;
        *slot = u8::from_str_radix(&hex_only[start..start + 2], 16).ok()?;
    }
    Some(out)
}

/// Formats a 6-byte big-endian Bluetooth address as a canonical URI-safe `device_key`
/// (`AABBCCDDEEFF`).
pub fn format_bt_device_key(bytes: [u8; 6]) -> String {
    format!(
        "{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    )
}

/// Formats a 6-byte big-endian Bluetooth address as colon-separated uppercase (`AA:BB:CC:DD:EE:FF`).
pub fn format_bt_address(bytes: [u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    )
}

/// Converts big-endian display MAC bytes into Linux kernel `bdaddr_t` little-endian byte order.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn bt_bytes_to_linux_bdaddr(bytes: [u8; 6]) -> [u8; 6] {
    [bytes[5], bytes[4], bytes[3], bytes[2], bytes[1], bytes[0]]
}

/// Converts big-endian display MAC bytes into Windows `BTH_ADDR` (`u64`, low 48 bits).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn bt_bytes_to_windows_u64(bytes: [u8; 6]) -> u64 {
    (u64::from(bytes[0]) << 40)
        | (u64::from(bytes[1]) << 32)
        | (u64::from(bytes[2]) << 24)
        | (u64::from(bytes[3]) << 16)
        | (u64::from(bytes[4]) << 8)
        | u64::from(bytes[5])
}

/// Converts Windows `BTH_ADDR` (`u64`, low 48 bits) into big-endian display MAC bytes.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn bt_bytes_from_windows_u64(addr: u64) -> [u8; 6] {
    [
        ((addr >> 40) & 0xFF) as u8,
        ((addr >> 32) & 0xFF) as u8,
        ((addr >> 24) & 0xFF) as u8,
        ((addr >> 16) & 0xFF) as u8,
        ((addr >> 8) & 0xFF) as u8,
        (addr & 0xFF) as u8,
    ]
}

/// Returns true when `uuid` matches the standard Bluetooth Classic SPP UUID (`0x1101`).
pub fn is_spp_uuid(uuid: &str) -> bool {
    let trimmed = uuid.trim();
    trimmed.eq_ignore_ascii_case(SPP_UUID)
        || trimmed.eq_ignore_ascii_case("1101")
        || trimmed.eq_ignore_ascii_case("00001101")
}

/// Platform-independent projection of WinRT `Windows.Devices.Radios.RadioState` for testing.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowsRadioPowerState {
    Unknown,
    On,
    Off,
    Disabled,
}

/// Per-adapter WinRT capability and radio power evidence keyed by non-zero 48-bit Bluetooth address.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowsBtAdapterEvidence {
    pub radio_state: Option<WindowsRadioPowerState>,
    pub classic_supported: Option<bool>,
}

/// Decides whether a Windows Bluetooth Classic radio is positively confirmed powered ON and
/// supports Classic Bluetooth. Fails closed (`false`) on Off, Disabled, Unknown, or query errors.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_windows_classic_bt_powered(
    radio_state: Option<WindowsRadioPowerState>,
    classic_supported: Option<bool>,
) -> bool {
    radio_state == Some(WindowsRadioPowerState::On) && classic_supported == Some(true)
}

/// Resolves whether a specific Win32-enumerated Bluetooth radio (`addr_u64`) is confirmed powered
/// ON for Classic Bluetooth using ONLY exact non-zero Bluetooth address matching against WinRT
/// adapter evidence.
///
/// Fails closed (`false`) when the radio's address is unknown/zero or no WinRT adapter with that
/// exact address provided positive `RadioState::On && IsClassicSupported() == true` evidence
/// (never applies another radio's or an address-less default adapter's state to unrelated radios).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn resolve_windows_radio_classic_powered(
    addr_u64: Option<u64>,
    evidence_by_addr: &std::collections::HashMap<u64, WindowsBtAdapterEvidence>,
) -> bool {
    let Some(addr) = addr_u64.filter(|&a| a != 0) else {
        return false;
    };
    evidence_by_addr
        .get(&addr)
        .is_some_and(|ev| is_windows_classic_bt_powered(ev.radio_state, ev.classic_supported))
}

/// Decides whether a Windows Bluetooth adapter is positively confirmed powered ON, supports
/// Low Energy (BLE), AND supports the BLE Central (GATT client) role. Fails closed (`false`) on
/// Off, Disabled, Unknown, missing central role, or query errors.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_windows_ble_powered(
    radio_state: Option<WindowsRadioPowerState>,
    le_supported: Option<bool>,
    central_supported: Option<bool>,
) -> bool {
    radio_state == Some(WindowsRadioPowerState::On)
        && le_supported == Some(true)
        && central_supported == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_bt_and_ble_power_evaluators_fail_closed_unless_radio_on_and_supported() {
        assert!(is_windows_classic_bt_powered(
            Some(WindowsRadioPowerState::On),
            Some(true)
        ));
        assert!(!is_windows_classic_bt_powered(
            Some(WindowsRadioPowerState::Off),
            Some(true)
        ));
        assert!(!is_windows_classic_bt_powered(
            Some(WindowsRadioPowerState::Disabled),
            Some(true)
        ));
        assert!(!is_windows_classic_bt_powered(
            Some(WindowsRadioPowerState::Unknown),
            Some(true)
        ));
        assert!(!is_windows_classic_bt_powered(None, Some(true)));
        assert!(!is_windows_classic_bt_powered(
            Some(WindowsRadioPowerState::On),
            Some(false)
        ));
        assert!(!is_windows_classic_bt_powered(
            Some(WindowsRadioPowerState::On),
            None
        ));

        // Per-adapter Classic BT address matching must never smear default/unknown radio state.
        let mut evidence = std::collections::HashMap::new();
        evidence.insert(
            0x0200_0000_0001,
            WindowsBtAdapterEvidence {
                radio_state: Some(WindowsRadioPowerState::On),
                classic_supported: Some(true),
            },
        );
        evidence.insert(
            0x0200_0000_0002,
            WindowsBtAdapterEvidence {
                radio_state: Some(WindowsRadioPowerState::Off),
                classic_supported: Some(true),
            },
        );
        assert!(resolve_windows_radio_classic_powered(
            Some(0x0200_0000_0001),
            &evidence
        ));
        assert!(!resolve_windows_radio_classic_powered(
            Some(0x0200_0000_0002),
            &evidence
        ));
        assert!(
            !resolve_windows_radio_classic_powered(Some(0x0200_0000_0003), &evidence),
            "unmatched radio must fail closed instead of inheriting another adapter's state"
        );
        assert!(!resolve_windows_radio_classic_powered(None, &evidence));
        assert!(!resolve_windows_radio_classic_powered(Some(0), &evidence));
        assert!(
            !resolve_windows_radio_classic_powered(
                Some(0x0200_0000_0001),
                &std::collections::HashMap::new()
            ),
            "empty WinRT evidence map (e.g. missing default address) must fail closed"
        );

        assert!(is_windows_ble_powered(
            Some(WindowsRadioPowerState::On),
            Some(true),
            Some(true)
        ));
        assert!(!is_windows_ble_powered(
            Some(WindowsRadioPowerState::On),
            Some(true),
            Some(false)
        ));
        assert!(!is_windows_ble_powered(
            Some(WindowsRadioPowerState::On),
            Some(true),
            None
        ));
        assert!(!is_windows_ble_powered(
            Some(WindowsRadioPowerState::Off),
            Some(true),
            Some(true)
        ));
        assert!(!is_windows_ble_powered(None, Some(true), Some(true)));
        assert!(!is_windows_ble_powered(
            Some(WindowsRadioPowerState::On),
            Some(false),
            Some(true)
        ));
    }

    #[test]
    fn bt_address_parsing_formatting_and_endian_conversions() {
        let bytes = parse_bt_address("02:00:00:aa:bb:cc").unwrap();
        assert_eq!(bytes, [0x02, 0x00, 0x00, 0xAA, 0xBB, 0xCC]);
        assert_eq!(parse_bt_address("02-00-00-AA-BB-CC"), Some(bytes));
        assert_eq!(parse_bt_address("020000aabbcc"), Some(bytes));
        assert_eq!(parse_bt_address("invalid"), None);
        assert_eq!(parse_bt_address("02:00:00:AA:BB"), None);

        assert_eq!(format_bt_device_key(bytes), "020000AABBCC");
        assert_eq!(format_bt_address(bytes), "02:00:00:AA:BB:CC");
        assert_eq!(
            bt_bytes_to_linux_bdaddr(bytes),
            [0xCC, 0xBB, 0xAA, 0x00, 0x00, 0x02]
        );
        let win = bt_bytes_to_windows_u64(bytes);
        assert_eq!(win, 0x0000_0200_00AA_BBCC);
        assert_eq!(bt_bytes_from_windows_u64(win), bytes);

        assert!(is_spp_uuid("00001101-0000-1000-8000-00805f9b34fb"));
        assert!(is_spp_uuid(SPP_UUID));
        assert!(is_spp_uuid("1101"));
        assert!(!is_spp_uuid("0000110b-0000-1000-8000-00805f9b34fb"));
    }
}
