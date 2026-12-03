//! Windows USB transport backend using the inbox USBPRINT driver interface
//! (`GUID_DEVINTERFACE_USBPRINT`) via `SetupAPI`, `CreateFileW`, `ReadFile`, `WriteFile`, and
//! `DeviceIoControl`. No driver replacement (WinUSB / Zadig) is required.

#[path = "windows_meta.rs"]
mod meta;

use crate::{
    agent_warn,
    identify::{UsbDeviceSummary, parse_ieee1284_bytes, passes_hardware_gate},
    usb::{
        BoxFuture, ControlRequest, MAX_IEEE1284_BUFFER, UsbBackend, UsbDeviceHandle, UsbError,
        UsbHotplugEvent, UsbResult,
        editor_lite_match::{
            EditorLiteMatchResult, EditorLiteSnapshot, match_switched_brother_printer,
        },
        write_editor_lite_switch_file,
    },
};
use lp_agent_proto::{
    USB_CLASS_MASS_STORAGE, USB_CLASS_PRINTER, VENDOR_BROTHER, build_usb_device_key,
};
use std::{
    collections::{HashMap, HashSet},
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    time::Duration,
};
use tokio::{sync::mpsc, time::Instant};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        },
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_DEVICE_NOT_CONNECTED, ERROR_IO_PENDING,
            ERROR_NO_MORE_ITEMS, ERROR_SHARING_VIOLATION, GENERIC_READ, GENERIC_WRITE,
            GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, WriteFile,
        },
        System::{
            IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED},
            Threading::{CreateEventW, CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
    },
    core::GUID,
};

/// `GUID_DEVINTERFACE_USBPRINT`: `{28D78FAD-5A12-11D1-AE5B-0000F803A8C2}`.
const GUID_DEVINTERFACE_USBPRINT: GUID = GUID {
    data1: 0x28D7_8FAD,
    data2: 0x5A12,
    data3: 0x11D1,
    data4: [0xAE, 0x5B, 0x00, 0x00, 0xF8, 0x03, 0xA8, 0xC2],
};

/// Standard WDK USBPRINT IOCTL codes.
const IOCTL_USBPRINT_GET_LPT_STATUS: u32 = 0x0022_0030;
const IOCTL_USBPRINT_GET_1284_ID: u32 = 0x0022_0034;
const IOCTL_USBPRINT_VENDOR_GET_COMMAND: u32 = 0x0022_003C;
const IOCTL_USBPRINT_SOFT_RESET: u32 = 0x0022_0040;

const LOCATION_WARNING_NO_SERIAL: &str = "无序列号，换口将变地址";

#[derive(Debug, Default)]
pub struct WindowsUsbBackend;

impl WindowsUsbBackend {
    pub fn new() -> Self {
        Self
    }
}

#[derive(Debug, Clone)]
struct EnumeratedUsbPrint {
    device_path: String,
    summary: UsbDeviceSummary,
}

impl UsbBackend for WindowsUsbBackend {
    fn enumerate(&self) -> BoxFuture<'_, UsbResult<Vec<UsbDeviceSummary>>> {
        Box::pin(async {
            tokio::task::spawn_blocking(enumerate_blocking)
                .await
                .map_err(|e| UsbError::Io(e.to_string()))?
                .map(|items| items.into_iter().map(|i| i.summary).collect())
        })
    }

    fn open_exclusive<'a>(
        &'a self,
        device_key: &'a str,
    ) -> BoxFuture<'a, UsbResult<Box<dyn UsbDeviceHandle>>> {
        let key = device_key.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || open_exclusive_blocking(&key))
                .await
                .map_err(|e| UsbError::Io(e.to_string()))?
        })
    }

    fn subscribe_hotplug(&self) -> UsbResult<mpsc::UnboundedReceiver<UsbHotplugEvent>> {
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut known: HashMap<String, UsbDeviceSummary> = HashMap::new();
            if let Ok(Ok(initial)) = tokio::task::spawn_blocking(enumerate_blocking).await {
                for item in initial {
                    known.insert(item.summary.device_key.clone(), item.summary);
                }
            }
            let mut interval = tokio::time::interval(Duration::from_secs(2));
            loop {
                interval.tick().await;
                let Ok(Ok(current)) = tokio::task::spawn_blocking(enumerate_blocking).await else {
                    continue;
                };
                let mut seen = HashSet::new();
                for item in current {
                    let key = item.summary.device_key.clone();
                    seen.insert(key.clone());
                    if let std::collections::hash_map::Entry::Vacant(entry) = known.entry(key) {
                        entry.insert(item.summary.clone());
                        if tx
                            .send(UsbHotplugEvent::Attached(Box::new(item.summary)))
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                let removed: Vec<String> = known
                    .keys()
                    .filter(|k| !seen.contains(*k))
                    .cloned()
                    .collect();
                for key in removed {
                    known.remove(&key);
                    if tx
                        .send(UsbHotplugEvent::Detached { device_key: key })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        });
        Ok(rx)
    }

    fn switch_editor_lite<'a>(
        &'a self,
        device_key: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Option<String>>> {
        let key = device_key.to_owned();
        Box::pin(async move {
            let list = self.enumerate().await?;
            let dev = list
                .iter()
                .find(|d| d.device_key == key)
                .cloned()
                .ok_or(UsbError::NotFound)?;
            if dev.vid != VENDOR_BROTHER || dev.interface_class != USB_CLASS_MASS_STORAGE {
                return Err(UsbError::NotWhitelisted);
            }
            let snapshot = EditorLiteSnapshot::capture(&list, &key).ok_or(UsbError::NotFound)?;
            let mount = dev
                .mount_path
                .ok_or(UsbError::Io("未发现模式切换卷".into()))?;

            tokio::task::spawn_blocking(move || write_editor_lite_switch_file(&mount))
                .await
                .map_err(|e| UsbError::Io(e.to_string()))??;

            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let current = self.enumerate().await?;
                match match_switched_brother_printer(&snapshot, &current) {
                    EditorLiteMatchResult::Matched(new_key) => return Ok(Some(new_key)),
                    EditorLiteMatchResult::Ambiguous(reason) => {
                        agent_warn!(
                            "usb",
                            "精简模式切换后无法唯一确认目标设备，未自动加入已选，请重新运行 lp-agent setup device={key} reason={reason}"
                        );
                        return Ok(None);
                    }
                    EditorLiteMatchResult::Pending => {}
                }
            }
            let final_list = self.enumerate().await.unwrap_or_default();
            if !final_list.iter().any(|d| d.device_key == key) {
                agent_warn!(
                    "usb",
                    "精简模式盘符已退出但未能唯一对应新设备，未自动加入已选，请重新运行 lp-agent setup device={key}"
                );
                return Ok(None);
            }
            Err(UsbError::Timeout)
        })
    }
}

struct OwnedHandle(HANDLE);

// Safety: Win32 file/mutex handles are safely transferable across worker threads; access is
// serialized by `&mut self` on `WindowsUsbHandle`.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct NamedPortMutex(HANDLE);

unsafe impl Send for NamedPortMutex {}

impl Drop for NamedPortMutex {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }
}

struct WindowsUsbHandle {
    summary: UsbDeviceSummary,
    handle: OwnedHandle,
    _port_mutex: Option<NamedPortMutex>,
}

impl UsbDeviceHandle for WindowsUsbHandle {
    fn summary(&self) -> &UsbDeviceSummary {
        &self.summary
    }

    fn bulk_write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<usize>> {
        let raw_handle = self.handle.0 as usize;
        let payload = data.to_vec();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                overlapped_write(raw_handle as HANDLE, &payload, timeout)
            })
            .await
            .map_err(|e| UsbError::Io(e.to_string()))?
        })
    }

    fn bulk_read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Vec<u8>>> {
        let raw_handle = self.handle.0 as usize;
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                overlapped_read(raw_handle as HANDLE, max_len, timeout)
            })
            .await
            .map_err(|e| UsbError::Io(e.to_string()))?
        })
    }

    fn control_transfer<'a>(
        &'a mut self,
        req: ControlRequest,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Vec<u8>>> {
        let vid = self.summary.vid;
        let raw_handle = self.handle.0 as usize;
        Box::pin(async move {
            req.validate_for_vendor(vid)?;
            tokio::task::spawn_blocking(move || {
                execute_usbprint_ioctl(raw_handle as HANDLE, req, timeout)
            })
            .await
            .map_err(|e| UsbError::Io(e.to_string()))?
        })
    }

    fn read_device_id<'a>(&'a mut self, timeout: Duration) -> BoxFuture<'a, UsbResult<String>> {
        Box::pin(async move {
            let raw = self
                .control_transfer(
                    ControlRequest::PrinterGetDeviceId {
                        max_len: MAX_IEEE1284_BUFFER as u16,
                    },
                    timeout,
                )
                .await?;
            parse_ieee1284_bytes(&raw)
                .map(|id| id.raw)
                .ok_or_else(|| UsbError::Io("无法解析设备标识串".into()))
        })
    }

    fn close(self: Box<Self>) -> BoxFuture<'static, UsbResult<()>> {
        Box::pin(async move {
            drop(self);
            Ok(())
        })
    }
}

fn enumerate_blocking() -> UsbResult<Vec<EnumeratedUsbPrint>> {
    let mut results = enumerate_usbprint_interfaces()?;
    // Also detect mounted Brother Editor Lite volumes exposing `ptlite.prn` at drive root.
    // Hardware-anchored keys only (serial / container_id / physical USB port); NEVER use volatile
    // drive letters as identity keys.
    for letter in b'D'..=b'Z' {
        let ch = letter as char;
        let root = PathBuf::from(format!("{ch}:\\"));
        if root.join("ptlite.prn").is_file() {
            let (serial, container_id, physical_port) = meta::query_drive_hardware_anchors(ch);
            let Some(key) = crate::usb::editor_lite_match::build_windows_editor_lite_key(
                serial.as_deref(),
                container_id.as_deref(),
                physical_port.as_deref(),
            ) else {
                crate::agent_warn!(
                    "usb",
                    "跳过缺少硬件锚点的 Brother Editor Lite 卷，不使用盘符作为设备标识 drive={ch}:"
                );
                continue;
            };
            let location_warning = serial
                .is_none()
                .then(|| LOCATION_WARNING_NO_SERIAL.to_owned());
            results.push(EnumeratedUsbPrint {
                device_path: root.to_string_lossy().into_owned(),
                summary: UsbDeviceSummary {
                    device_key: key,
                    vid: VENDOR_BROTHER,
                    pid: 0x2000,
                    interface_class: USB_CLASS_MASS_STORAGE,
                    interface_number: 0,
                    serial,
                    port_path: physical_port,
                    container_id,
                    location_warning,
                    manufacturer_string: Some("Brother".into()),
                    product_string: None,
                    ieee1284_id: None,
                    hardware_id: None,
                    mount_path: Some(root),
                },
            });
        }
    }
    Ok(results)
}

fn enumerate_usbprint_interfaces() -> UsbResult<Vec<EnumeratedUsbPrint>> {
    let dev_info: HDEVINFO = unsafe {
        SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_USBPRINT,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if dev_info == INVALID_HANDLE_VALUE as HDEVINFO {
        return Err(map_win32_error(unsafe { GetLastError() }));
    }

    struct DevInfoGuard(HDEVINFO);
    impl Drop for DevInfoGuard {
        fn drop(&mut self) {
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
    let _guard = DevInfoGuard(dev_info);

    let mut out = Vec::new();
    let mut index: u32 = 0;
    loop {
        let mut iface_data: SP_DEVICE_INTERFACE_DATA = unsafe { zeroed() };
        iface_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(
                dev_info,
                null(),
                &GUID_DEVINTERFACE_USBPRINT,
                index,
                &mut iface_data,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            return Err(map_win32_error(err));
        }
        index += 1;

        let Some((device_path, dev_data)) =
            meta::get_interface_path_and_devinfo(dev_info, &mut iface_data)
        else {
            continue;
        };
        let Some((vid, pid, instance_serial)) = parse_windows_usb_path(&device_path) else {
            continue;
        };
        if !passes_hardware_gate(vid, USB_CLASS_PRINTER) {
            continue;
        }

        let (container_id, port_path) = meta::query_devinfo_container_and_port(dev_info, &dev_data);
        let (device_key, used_fallback) =
            build_usb_device_key(vid, pid, instance_serial.as_deref(), Some(&device_path));
        let ieee1284_id = try_read_1284_id_brief(&device_path);

        out.push(EnumeratedUsbPrint {
            device_path,
            summary: UsbDeviceSummary {
                device_key,
                vid,
                pid,
                interface_class: USB_CLASS_PRINTER,
                interface_number: 0,
                serial: instance_serial,
                port_path,
                container_id,
                location_warning: used_fallback.then(|| LOCATION_WARNING_NO_SERIAL.to_owned()),
                manufacturer_string: None,
                product_string: None,
                ieee1284_id,
                hardware_id: None,
                mount_path: None,
            },
        });
    }
    Ok(out)
}

fn open_exclusive_blocking(device_key: &str) -> UsbResult<Box<dyn UsbDeviceHandle>> {
    let items = enumerate_usbprint_interfaces()?;
    let item = items
        .into_iter()
        .find(|i| i.summary.device_key == device_key)
        .ok_or(UsbError::NotFound)?;

    let port_mutex = if item.summary.vid == VENDOR_BROTHER {
        try_acquire_brother_port_mutex(&item.summary.device_key)?
    } else {
        None
    };

    let wide = to_wide_nul(&item.device_path);
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0, // Exclusive share mode so Spooler/other processes cannot interleave bytes.
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(map_win32_error(unsafe { GetLastError() }));
    }
    let handle = OwnedHandle(raw);
    let mut summary = item.summary;
    if summary.ieee1284_id.is_none()
        && let Ok(bytes) = execute_usbprint_ioctl(
            handle.0,
            ControlRequest::PrinterGetDeviceId {
                max_len: MAX_IEEE1284_BUFFER as u16,
            },
            Duration::from_secs(2),
        )
        && let Some(parsed) = parse_ieee1284_bytes(&bytes)
    {
        summary.ieee1284_id = Some(parsed.raw);
    }

    Ok(Box::new(WindowsUsbHandle {
        summary,
        handle,
        _port_mutex: port_mutex,
    }))
}

fn try_read_1284_id_brief(device_path: &str) -> Option<String> {
    let wide = to_wide_nul(device_path);
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return None;
    }
    let handle = OwnedHandle(raw);
    let bytes = execute_usbprint_ioctl(
        handle.0,
        ControlRequest::PrinterGetDeviceId {
            max_len: MAX_IEEE1284_BUFFER as u16,
        },
        Duration::from_secs(2),
    )
    .ok()?;
    parse_ieee1284_bytes(&bytes).map(|id| id.raw)
}

fn try_acquire_brother_port_mutex(device_key: &str) -> UsbResult<Option<NamedPortMutex>> {
    let name = format!("Global\\{device_key} OpenPort");
    let wide = to_wide_nul(&name);
    let h = unsafe { CreateMutexW(null(), 0, wide.as_ptr()) };
    if h.is_null() {
        return Ok(None);
    }
    let wait = unsafe { WaitForSingleObject(h, 0) };
    if wait == WAIT_OBJECT_0 {
        Ok(Some(NamedPortMutex(h)))
    } else {
        unsafe {
            CloseHandle(h);
        }
        if wait == WAIT_TIMEOUT {
            Err(UsbError::Busy)
        } else {
            Ok(None)
        }
    }
}

fn execute_usbprint_ioctl(
    handle: HANDLE,
    req: ControlRequest,
    timeout: Duration,
) -> UsbResult<Vec<u8>> {
    let (ioctl, in_buf, out_len): (u32, Vec<u8>, usize) = match req {
        ControlRequest::PrinterGetDeviceId { max_len } => (
            IOCTL_USBPRINT_GET_1284_ID,
            Vec::new(),
            usize::from(max_len).min(MAX_IEEE1284_BUFFER),
        ),
        ControlRequest::PrinterGetPortStatus => (IOCTL_USBPRINT_GET_LPT_STATUS, Vec::new(), 1),
        ControlRequest::PrinterSoftReset => (IOCTL_USBPRINT_SOFT_RESET, Vec::new(), 0),
        ControlRequest::EpsonVendorGet {
            request,
            value,
            length,
            ..
        } => {
            let [lo, hi] = value.to_le_bytes();
            (
                IOCTL_USBPRINT_VENDOR_GET_COMMAND,
                vec![request, hi, lo],
                usize::from(length),
            )
        }
    };
    let mut out_buf = vec![0u8; out_len];
    let mut returned: u32 = 0;
    let event = create_manual_event()?;
    let mut ov: OVERLAPPED = unsafe { zeroed() };
    ov.hEvent = event.0;

    let ok = unsafe {
        DeviceIoControl(
            handle,
            ioctl,
            if in_buf.is_empty() {
                null()
            } else {
                in_buf.as_ptr().cast()
            },
            in_buf.len() as u32,
            if out_buf.is_empty() {
                null_mut()
            } else {
                out_buf.as_mut_ptr().cast()
            },
            out_buf.len() as u32,
            &mut returned,
            &mut ov,
        )
    };
    let n = finish_overlapped(handle, &mut ov, ok, returned, timeout)?;
    out_buf.truncate(n as usize);
    Ok(out_buf)
}

fn overlapped_write(handle: HANDLE, data: &[u8], timeout: Duration) -> UsbResult<usize> {
    if data.is_empty() {
        return Ok(0);
    }
    let event = create_manual_event()?;
    let mut ov: OVERLAPPED = unsafe { zeroed() };
    ov.hEvent = event.0;
    let mut written: u32 = 0;
    let ok = unsafe {
        WriteFile(
            handle,
            data.as_ptr(),
            data.len().min(u32::MAX as usize) as u32,
            &mut written,
            &mut ov,
        )
    };
    let n = finish_overlapped(handle, &mut ov, ok, written, timeout)?;
    Ok(n as usize)
}

fn overlapped_read(handle: HANDLE, max_len: usize, timeout: Duration) -> UsbResult<Vec<u8>> {
    // Round read buffer to at least 64 bytes (USB 1.1 full-speed bulk max packet size).
    let buf_len = max_len.max(64);
    let mut buf = vec![0u8; buf_len];
    let event = create_manual_event()?;
    let mut ov: OVERLAPPED = unsafe { zeroed() };
    ov.hEvent = event.0;
    let mut read: u32 = 0;
    let ok = unsafe {
        ReadFile(
            handle,
            buf.as_mut_ptr(),
            buf.len().min(u32::MAX as usize) as u32,
            &mut read,
            &mut ov,
        )
    };
    let n = finish_overlapped(handle, &mut ov, ok, read, timeout)?;
    buf.truncate(n as usize);
    Ok(buf)
}

fn create_manual_event() -> UsbResult<OwnedHandle> {
    let h = unsafe { CreateEventW(null(), 1, 0, null()) };
    if h.is_null() {
        return Err(map_win32_error(unsafe { GetLastError() }));
    }
    Ok(OwnedHandle(h))
}

fn finish_overlapped(
    handle: HANDLE,
    ov: &mut OVERLAPPED,
    immediate_ok: i32,
    immediate_len: u32,
    timeout: Duration,
) -> UsbResult<u32> {
    if immediate_ok != 0 {
        return Ok(immediate_len);
    }
    let err = unsafe { GetLastError() };
    if err != ERROR_IO_PENDING {
        return Err(map_win32_error(err));
    }
    let ms = timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
    let wait = unsafe { WaitForSingleObject(ov.hEvent, ms) };
    if wait == WAIT_TIMEOUT {
        unsafe {
            CancelIoEx(handle, ov);
        }
        let mut ignored: u32 = 0;
        let _ = unsafe { GetOverlappedResult(handle, ov, &mut ignored, 1) };
        return Err(UsbError::Timeout);
    }
    if wait != WAIT_OBJECT_0 {
        return Err(map_win32_error(unsafe { GetLastError() }));
    }
    let mut transferred: u32 = 0;
    let done = unsafe { GetOverlappedResult(handle, ov, &mut transferred, 0) };
    if done == 0 {
        return Err(map_win32_error(unsafe { GetLastError() }));
    }
    Ok(transferred)
}

/// Parses `vid_xxxx&pid_yyyy` and optional serial segment from a Windows device interface path.
fn parse_windows_usb_path(path: &str) -> Option<(u16, u16, Option<String>)> {
    let lower = path.to_ascii_lowercase();
    let vid_pos = lower.find("vid_")?;
    let vid = u16::from_str_radix(lower.get(vid_pos + 4..vid_pos + 8)?, 16).ok()?;
    let pid_pos = lower.find("pid_")?;
    let pid = u16::from_str_radix(lower.get(pid_pos + 4..pid_pos + 8)?, 16).ok()?;

    let segments: Vec<&str> = path.split('#').collect();
    let serial = segments.get(2).and_then(|seg| {
        let s = seg.trim();
        // Windows generates `&` instance IDs when no USB serial number descriptor is present.
        if s.is_empty() || s.contains('&') {
            None
        } else {
            Some(s.to_owned())
        }
    });
    Some((vid, pid, serial))
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn map_win32_error(code: u32) -> UsbError {
    match code {
        ERROR_ACCESS_DENIED => UsbError::PermissionDenied,
        ERROR_SHARING_VIOLATION => UsbError::Busy,
        ERROR_DEVICE_NOT_CONNECTED => UsbError::Detached,
        _ => UsbError::Io(format!("Win32 错误码 {code}")),
    }
}
