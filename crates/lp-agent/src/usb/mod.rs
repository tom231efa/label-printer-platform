//! OS-independent USB transport abstraction, strict control-request allowlist, Editor Lite
//! switching helper, and platform backend selection.

pub mod editor_lite_match;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod mock;
#[cfg(target_os = "windows")]
pub mod windows;

use crate::identify::UsbDeviceSummary;
use lp_agent_proto::{EpsonEp0Recipient, VENDOR_EPSON, VENDOR_KSUN};
use std::{
    fs::{self, OpenOptions},
    future::Future,
    io::{Seek, SeekFrom, Write},
    path::Path,
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use thiserror::Error;
use tokio::sync::mpsc;

/// Boxed future type for object-safe async USB transport traits.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Fixed 11-byte Brother Editor Lite switch sequence (`ESC i a 01` + `ESC i U f 00 00 00`).
pub const EDITOR_LITE_SWITCH_PAYLOAD: [u8; 11] = [
    0x1B, 0x69, 0x61, 0x01, 0x1B, 0x69, 0x55, 0x66, 0x00, 0x00, 0x00,
];
const MAX_EDITOR_LITE_FILE_BYTES: u64 = 1024 * 1024;
/// Windows USBPRINT `IOCTL_USBPRINT_GET_1284_ID` safe maximum buffer size (4094 bytes).
pub const MAX_IEEE1284_BUFFER: usize = 4094;

/// Errors produced by USB transport backends.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UsbError {
    #[error("未找到目标设备")]
    NotFound,
    #[error("设备不在白名单内")]
    NotWhitelisted,
    #[error("设备正被占用")]
    Busy,
    #[error("缺少设备访问权限")]
    PermissionDenied,
    #[error("设备已断开")]
    Detached,
    #[error("设备读写超时")]
    Timeout,
    #[error("设备拒绝该控制请求")]
    Stall,
    #[error("写入不完整（{written}/{expected}）")]
    ShortWrite { written: usize, expected: usize },
    #[error("{0}")]
    Unsupported(&'static str),
    #[error("设备通信失败：{0}")]
    Io(String),
}

pub type UsbResult<T> = Result<T, UsbError>;

/// Explicitly allowlisted USB EP0 control operations.
///
/// The agent never exposes arbitrary USB control transfers. Only standard USB Printer Class
/// requests and documented Epson vendor status/ownership requests (`0x01..=0x04`) are representable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlRequest {
    /// USB Printer Class `GET_DEVICE_ID` (Class IN, `bRequest = 0x00`).
    PrinterGetDeviceId { max_len: u16 },
    /// USB Printer Class `GET_PORT_STATUS` (Class IN, `bRequest = 0x01`, 1 byte).
    PrinterGetPortStatus,
    /// USB Printer Class `SOFT_RESET` (Class OUT, `bRequest = 0x02`, 0 bytes).
    PrinterSoftReset,
    /// Epson EP0 Vendor IN command (`bRequest` strictly limited to `0x01..=0x04`).
    EpsonVendorGet {
        request: u8,
        value: u16,
        length: u16,
        recipient: EpsonEp0Recipient,
    },
}

impl ControlRequest {
    /// Validates that the request obeys the immutable hardware allowlist for `vid`.
    pub fn validate_for_vendor(&self, vid: u16) -> UsbResult<()> {
        match *self {
            Self::PrinterGetDeviceId { max_len } => {
                if usize::from(max_len) > MAX_IEEE1284_BUFFER || max_len == 0 {
                    return Err(UsbError::Io("标识串请求长度无效".into()));
                }
                Ok(())
            }
            Self::PrinterGetPortStatus | Self::PrinterSoftReset => Ok(()),
            Self::EpsonVendorGet {
                request, length, ..
            } => {
                if !matches!(vid, VENDOR_EPSON | VENDOR_KSUN) {
                    return Err(UsbError::NotWhitelisted);
                }
                if !matches!(request, 0x01..=0x04) {
                    return Err(UsbError::NotWhitelisted);
                }
                if length == 0 || length > 256 {
                    return Err(UsbError::Io("控制请求长度无效".into()));
                }
                Ok(())
            }
        }
    }
}

/// Hotplug notifications emitted by a [`UsbBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbHotplugEvent {
    Attached(Box<UsbDeviceSummary>),
    Detached { device_key: String },
}

/// Exclusive open handle to one whitelisted USB Printer Class device.
pub trait UsbDeviceHandle: Send {
    fn summary(&self) -> &UsbDeviceSummary;

    /// Performs one bulk OUT write, returning the exact byte count transferred.
    fn bulk_write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<usize>>;

    /// Performs one bulk IN read with timeout, returning received bytes (may be empty on ZLP).
    fn bulk_read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Vec<u8>>>;

    /// Executes an allowlisted EP0 control request.
    fn control_transfer<'a>(
        &'a mut self,
        req: ControlRequest,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Vec<u8>>>;

    /// Reads the raw IEEE-1284 Device ID string from the open device.
    fn read_device_id<'a>(&'a mut self, timeout: Duration) -> BoxFuture<'a, UsbResult<String>>;

    /// Explicitly closes the handle and releases the exclusive OS interface claim.
    fn close(self: Box<Self>) -> BoxFuture<'static, UsbResult<()>>;
}

/// Writes the full `data` slice across one or more bulk OUT transfers, failing with
/// [`UsbError::ShortWrite`] if the device accepts zero bytes before completion.
pub async fn bulk_write_all(
    handle: &mut dyn UsbDeviceHandle,
    data: &[u8],
    timeout: Duration,
) -> UsbResult<()> {
    let mut written = 0;
    while written < data.len() {
        let n = handle.bulk_write(&data[written..], timeout).await?;
        if n == 0 {
            return Err(UsbError::ShortWrite {
                written,
                expected: data.len(),
            });
        }
        written += n;
    }
    Ok(())
}

/// OS-independent USB bus backend.
pub trait UsbBackend: Send + Sync {
    /// Lists USB devices passing the immutable vendor/class hardware gate.
    fn enumerate(&self) -> BoxFuture<'_, UsbResult<Vec<UsbDeviceSummary>>>;

    /// Exclusively opens a whitelisted USB Printer Class device by `device_key`.
    fn open_exclusive<'a>(
        &'a self,
        device_key: &'a str,
    ) -> BoxFuture<'a, UsbResult<Box<dyn UsbDeviceHandle>>>;

    /// Subscribes to asynchronous USB attach/detach events.
    fn subscribe_hotplug(&self) -> UsbResult<mpsc::UnboundedReceiver<UsbHotplugEvent>>;

    /// Switches a Brother Editor Lite (USB Mass Storage) device to Printer Class mode and waits
    /// up to `timeout` for re-enumeration, returning the new `device_key` when detected.
    fn switch_editor_lite<'a>(
        &'a self,
        device_key: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Option<String>>>;
}

/// Creates the native USB backend for the current operating system.
pub fn default_usb_backend() -> Arc<dyn UsbBackend> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxUsbBackend::new())
    }
    #[cfg(target_os = "windows")]
    {
        Arc::new(windows::WindowsUsbBackend::new())
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos::MacosUsbBackend::new())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        Arc::new(UnsupportedUsbBackend)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
struct UnsupportedUsbBackend;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
impl UsbBackend for UnsupportedUsbBackend {
    fn enumerate(&self) -> BoxFuture<'_, UsbResult<Vec<UsbDeviceSummary>>> {
        Box::pin(async { Err(UsbError::Unsupported("当前系统暂不支持 USB")) })
    }

    fn open_exclusive<'a>(
        &'a self,
        _device_key: &'a str,
    ) -> BoxFuture<'a, UsbResult<Box<dyn UsbDeviceHandle>>> {
        Box::pin(async { Err(UsbError::Unsupported("当前系统暂不支持 USB")) })
    }

    fn subscribe_hotplug(&self) -> UsbResult<mpsc::UnboundedReceiver<UsbHotplugEvent>> {
        Err(UsbError::Unsupported("当前系统暂不支持 USB"))
    }

    fn switch_editor_lite<'a>(
        &'a self,
        _device_key: &'a str,
        _timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Option<String>>> {
        Box::pin(async { Err(UsbError::Unsupported("当前系统暂不支持 USB")) })
    }
}

/// Safely overwrites `<mount_root>/ptlite.prn` with the fixed 11-byte Brother Editor Lite switch
/// sequence zero-padded to the original file length.
///
/// Rejects symlinks, non-regular files, and files outside `11..=1 MiB`.
pub fn write_editor_lite_switch_file(mount_root: &Path) -> UsbResult<()> {
    let target = mount_root.join("ptlite.prn");
    let meta = fs::symlink_metadata(&target).map_err(|_| UsbError::NotFound)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(UsbError::NotWhitelisted);
    }
    let len = meta.len();
    if len < EDITOR_LITE_SWITCH_PAYLOAD.len() as u64 || len > MAX_EDITOR_LITE_FILE_BYTES {
        return Err(UsbError::Io("模式切换文件长度异常".into()));
    }
    let mut buf = vec![0u8; len as usize];
    buf[..EDITOR_LITE_SWITCH_PAYLOAD.len()].copy_from_slice(&EDITOR_LITE_SWITCH_PAYLOAD);

    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&target)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                UsbError::PermissionDenied
            } else {
                UsbError::Io(e.to_string())
            }
        })?;
    file.seek(SeekFrom::Start(0))
        .map_err(|e| UsbError::Io(e.to_string()))?;
    file.write_all(&buf)
        .map_err(|e| UsbError::Io(e.to_string()))?;
    file.sync_all().map_err(|e| UsbError::Io(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lp_agent_proto::{VENDOR_BROTHER, VENDOR_EPSON};

    #[test]
    fn control_request_enforces_vendor_and_opcode_allowlist() {
        let ok_epson = ControlRequest::EpsonVendorGet {
            request: 0x01,
            value: 0,
            length: 78,
            recipient: EpsonEp0Recipient::Interface,
        };
        assert!(ok_epson.validate_for_vendor(VENDOR_EPSON).is_ok());
        assert_eq!(
            ok_epson.validate_for_vendor(VENDOR_BROTHER),
            Err(UsbError::NotWhitelisted)
        );

        let bad_opcode = ControlRequest::EpsonVendorGet {
            request: 0x99,
            value: 0,
            length: 8,
            recipient: EpsonEp0Recipient::Interface,
        };
        assert_eq!(
            bad_opcode.validate_for_vendor(VENDOR_EPSON),
            Err(UsbError::NotWhitelisted)
        );

        assert!(
            ControlRequest::PrinterGetDeviceId { max_len: 4094 }
                .validate_for_vendor(VENDOR_BROTHER)
                .is_ok()
        );
        assert!(
            ControlRequest::PrinterGetDeviceId { max_len: 5000 }
                .validate_for_vendor(VENDOR_BROTHER)
                .is_err()
        );
    }

    #[test]
    fn editor_lite_switch_file_writes_zero_padded_fixed_sequence() {
        let dir = std::env::temp_dir().join(format!("lp-agent-el-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ptlite.prn");
        fs::write(&file, vec![0xAA; 64]).unwrap();

        write_editor_lite_switch_file(&dir).unwrap();
        let written = fs::read(&file).unwrap();
        assert_eq!(written.len(), 64);
        assert_eq!(&written[..11], &EDITOR_LITE_SWITCH_PAYLOAD);
        assert!(written[11..].iter().all(|&b| b == 0));

        let _ = fs::remove_file(&file);
        let _ = fs::remove_dir(&dir);
    }
}
