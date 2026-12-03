//! macOS USB transport stub (Phase 1 builds cleanly and reports unsupported at runtime).

use crate::{
    identify::UsbDeviceSummary,
    usb::{BoxFuture, UsbBackend, UsbDeviceHandle, UsbError, UsbHotplugEvent, UsbResult},
};
use std::time::Duration;
use tokio::sync::mpsc;

const MACOS_UNSUPPORTED: &str = "暂不支持 macOS USB";

#[derive(Debug, Default)]
pub struct MacosUsbBackend;

impl MacosUsbBackend {
    pub fn new() -> Self {
        Self
    }
}

impl UsbBackend for MacosUsbBackend {
    fn enumerate(&self) -> BoxFuture<'_, UsbResult<Vec<UsbDeviceSummary>>> {
        Box::pin(async { Err(UsbError::Unsupported(MACOS_UNSUPPORTED)) })
    }

    fn open_exclusive<'a>(
        &'a self,
        _device_key: &'a str,
    ) -> BoxFuture<'a, UsbResult<Box<dyn UsbDeviceHandle>>> {
        Box::pin(async { Err(UsbError::Unsupported(MACOS_UNSUPPORTED)) })
    }

    fn subscribe_hotplug(&self) -> UsbResult<mpsc::UnboundedReceiver<UsbHotplugEvent>> {
        Err(UsbError::Unsupported(MACOS_UNSUPPORTED))
    }

    fn switch_editor_lite<'a>(
        &'a self,
        _device_key: &'a str,
        _timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Option<String>>> {
        Box::pin(async { Err(UsbError::Unsupported(MACOS_UNSUPPORTED)) })
    }
}
