//! Bluetooth Low Energy (BLE GATT) backend abstraction, OS backend dispatch, and vendor GATT
//! protocol adapters (Brother standard BLE GATT and Epson Dialog SPS / DSPS).

pub mod brother_gatt;
pub mod epson_dsps;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod mock;
pub mod unsupported;
#[cfg(windows)]
pub mod windows;

#[cfg(test)]
mod tests;

use crate::channel::ChannelError;
use lp_agent_proto::ErrorCode;
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use thiserror::Error;

/// Boxed `Send` future returned by async [`BleBackend`] and [`BleGattConnection`] methods.
pub type BleFuture<'a, T> = Pin<Box<dyn Future<Output = BleResult<T>> + Send + 'a>>;

/// Result alias for BLE GATT operations.
pub type BleResult<T> = Result<T, BleError>;

/// Default minimum ATT MTU guaranteed by the Bluetooth LE specification.
pub const DEFAULT_BLE_MTU: u16 = 23;

/// Standard BLE Client Characteristic Configuration Descriptor (CCCD) UUID.
pub const STANDARD_CCCD_UUID: &str = "00002902-0000-1000-8000-00805f9b34fb";

/// Errors returned by OS BLE GATT backends and vendor GATT framing adapters.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BleError {
    #[error("当前系统暂不支持低功耗蓝牙")]
    NotSupported,
    #[error("蓝牙适配器不可用")]
    AdapterUnavailable(String),
    #[error("未找到低功耗蓝牙设备")]
    NotFound,
    #[error("低功耗蓝牙设备忙碌")]
    Busy,
    #[error("低功耗蓝牙通信超时")]
    Timeout,
    #[error("低功耗蓝牙连接已断开")]
    Detached,
    #[error("低功耗蓝牙权限不足")]
    PermissionDenied(String),
    #[error("低功耗蓝牙设备需要先在系统蓝牙设置中配对")]
    PairingRequired,
    #[error("低功耗蓝牙特征返回状态码 0x{0:02X}")]
    GattStatus(u8),
    #[error("低功耗蓝牙通信失败：{0}")]
    Io(String),
}

impl BleError {
    pub fn to_channel_error(&self) -> ChannelError {
        match self {
            Self::NotSupported => ChannelError::Unsupported("当前系统暂不支持低功耗蓝牙"),
            Self::AdapterUnavailable(msg) => ChannelError::Io(msg.clone()),
            Self::NotFound => ChannelError::NotFound,
            Self::Busy => ChannelError::Busy,
            Self::Timeout => ChannelError::Timeout,
            Self::Detached => ChannelError::Detached,
            Self::PermissionDenied(_) => ChannelError::PermissionDenied,
            Self::PairingRequired => ChannelError::ConnectRefused,
            Self::GattStatus(code) => {
                ChannelError::Io(format!("低功耗蓝牙特征状态码 0x{code:02X}"))
            }
            Self::Io(msg) => ChannelError::Io(msg.clone()),
        }
    }

    pub fn to_error_code(&self) -> ErrorCode {
        self.to_channel_error().to_error_code()
    }
}

/// Discovered GATT characteristic properties bitset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BleCharProps {
    pub read: bool,
    pub write: bool,
    pub write_without_response: bool,
    pub notify: bool,
    pub indicate: bool,
}

/// Discovered GATT characteristic metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BleCharacteristicInfo {
    /// Lowercase canonical 128-bit UUID string.
    pub uuid: String,
    pub properties: BleCharProps,
}

/// Single notification payload pushed by a peripheral GATT characteristic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BleGattNotification {
    /// Lowercase canonical 128-bit UUID of the notifying characteristic.
    pub characteristic_uuid: String,
    pub data: Vec<u8>,
}

/// Metadata for a paired or recently scanned BLE peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BleDeviceSummary {
    /// Stable URI-safe device key (normalized 12-hex MAC when available, else sanitized OS ID).
    pub device_key: String,
    /// Optional colon-separated Bluetooth address for display/logging (`02:00:00:...`).
    pub address: Option<String>,
    /// Advertised local name or OS-cached device name.
    pub name: Option<String>,
    /// True when the OS reports the peripheral as paired/bonded.
    pub paired: bool,
    /// True when the OS currently holds an active LE link.
    pub connected: bool,
    /// Lowercase canonical 128-bit GATT service UUIDs advertised or resolved by the OS.
    pub service_uuids: Vec<String>,
    /// Optional received signal strength indicator in dBm from a scan.
    pub rssi: Option<i16>,
}

/// Active GATT client connection to a single BLE peripheral.
pub trait BleGattConnection: Send {
    /// Returns the currently negotiated ATT MTU (at least [`DEFAULT_BLE_MTU`]).
    fn mtu(&self) -> u16;

    /// Requests an ATT MTU exchange up to `desired`, returning the actual negotiated MTU.
    ///
    /// Operating systems that auto-negotiate MTU (Linux BlueZ, Windows WinRT) return the
    /// OS-reported effective MTU or fall back to [`DEFAULT_BLE_MTU`].
    fn request_mtu(&mut self, desired: u16, timeout: Duration) -> BleFuture<'_, u16>;

    /// Discovers characteristics exposed under `service_uuid`.
    fn discover_characteristics(
        &mut self,
        service_uuid: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Vec<BleCharacteristicInfo>>;

    /// Subscribes to GATT notifications (and writes CCCD `0x0001` where applicable).
    fn enable_notify(
        &mut self,
        service_uuid: &str,
        char_uuid: &str,
        cccd_uuid: Option<&str>,
        timeout: Duration,
    ) -> BleFuture<'_, ()>;

    /// Unsubscribes from GATT notifications on `char_uuid`.
    fn disable_notify(
        &mut self,
        service_uuid: &str,
        char_uuid: &str,
        cccd_uuid: Option<&str>,
        timeout: Duration,
    ) -> BleFuture<'_, ()>;

    /// Reads the current value of a GATT characteristic (returns `Err(BleError::GattStatus(code))`
    /// when the peripheral replies with a non-zero ATT error status such as `0x80`).
    fn read_characteristic(
        &mut self,
        service_uuid: &str,
        char_uuid: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Vec<u8>>;

    /// Writes `data` to `char_uuid` using Write With Response (`with_response = true`) or Write
    /// Without Response (`with_response = false`).
    fn write_characteristic(
        &mut self,
        service_uuid: &str,
        char_uuid: &str,
        data: &[u8],
        with_response: bool,
        timeout: Duration,
    ) -> BleFuture<'_, ()>;

    /// Receives the next queued notification from any subscribed characteristic before `timeout`.
    /// Passing `Duration::ZERO` polls only already-buffered notifications without waiting.
    fn recv_notification(&mut self, timeout: Duration) -> BleFuture<'_, BleGattNotification>;

    /// Closes the GATT session and releases OS Bluetooth resources.
    fn disconnect(&mut self) -> BleFuture<'_, ()>;
}

/// Injectable platform abstraction for Bluetooth Low Energy discovery and GATT connections.
pub trait BleBackend: Send + Sync {
    /// Returns `true` when BLE GATT is implemented on this target OS.
    fn is_supported(&self) -> bool;

    /// Returns `true` when at least one local powered/enabled BLE-capable Bluetooth adapter is
    /// present on the host.
    fn has_enabled_adapter(&self) -> BleFuture<'_, bool> {
        let supported = self.is_supported();
        Box::pin(async move { Ok(supported) })
    }

    /// Reports how many concurrent BLE GATT connections this backend safely supports.
    ///
    /// Consumed by concurrency scheduling layers without coupling transport details to the
    /// scheduler.
    fn max_concurrent_connections(&self) -> usize;

    /// Enumerates paired/known BLE peripherals from OS state without starting an RF scan.
    fn enumerate_paired(&self) -> BleFuture<'_, Vec<BleDeviceSummary>>;

    /// Runs a single bounded active LE scan filtered by `service_uuids` for at most `duration`,
    /// stopping the scan unconditionally before returning.
    fn scan_once(
        &self,
        service_uuids: &[String],
        duration: Duration,
    ) -> BleFuture<'_, Vec<BleDeviceSummary>>;

    /// Establishes a GATT client connection to `device_key` within `timeout`.
    fn connect_gatt(
        &self,
        device_key: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Box<dyn BleGattConnection>>;
}

/// Normalizes a UUID string to lowercase trimmed form for case-insensitive comparison.
pub fn normalize_uuid(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Case-insensitive comparison of two BLE UUID strings.
pub fn uuid_eq(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Formats a 48-bit Bluetooth address (`0x020000AABBCC`) as colon-separated uppercase hex.
pub fn format_bt_address_u64(addr: u64) -> String {
    let b = addr.to_be_bytes();
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        b[2], b[3], b[4], b[5], b[6], b[7]
    )
}

/// Parses a 12-hex-character Bluetooth device key or colon/dash-separated address into a 48-bit `u64`.
pub fn parse_bt_address_u64(raw: &str) -> Option<u64> {
    let hex: String = raw
        .bytes()
        .filter(|b| b.is_ascii_hexdigit())
        .map(|b| (b as char).to_ascii_uppercase())
        .collect();
    if hex.len() != 12 {
        return None;
    }
    u64::from_str_radix(&hex, 16).ok()
}

/// Returns `true` when the current target OS has a native BLE GATT backend implementation.
pub const fn ble_supported() -> bool {
    cfg!(any(target_os = "linux", windows))
}

/// Instantiates the default BLE GATT backend for the current target operating system.
pub fn default_ble_backend() -> Arc<dyn BleBackend> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxBleBackend::new())
    }
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsBleBackend::new())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Arc::new(unsupported::UnsupportedBleBackend)
    }
}
