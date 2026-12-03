//! Explicit unsupported-OS stub for Bluetooth Low Energy GATT.

use crate::ble::{BleBackend, BleDeviceSummary, BleError, BleFuture, BleGattConnection};
use std::time::Duration;

/// Stub backend used on targets without native BLE support (e.g. macOS or BLE-disabled test harnesses).
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedBleBackend;

impl BleBackend for UnsupportedBleBackend {
    fn is_supported(&self) -> bool {
        false
    }

    fn max_concurrent_connections(&self) -> usize {
        0
    }

    fn enumerate_paired(&self) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        Box::pin(async { Err(BleError::NotSupported) })
    }

    fn scan_once(
        &self,
        _service_uuids: &[String],
        _duration: Duration,
    ) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        Box::pin(async { Err(BleError::NotSupported) })
    }

    fn connect_gatt(
        &self,
        _device_key: &str,
        _timeout: Duration,
    ) -> BleFuture<'_, Box<dyn BleGattConnection>> {
        Box::pin(async { Err(BleError::NotSupported) })
    }
}
