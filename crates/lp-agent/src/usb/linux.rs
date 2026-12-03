//! Linux USB transport backend built on pure-Rust `nusb` (usbfs) with kernel `usblp` detach/reattach,
//! non-disruptive sysfs IEEE-1284 reading, udev hotplug monitoring, and Brother Editor Lite support.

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
use futures_util::StreamExt;
use lp_agent_proto::{
    EpsonEp0Recipient, USB_CLASS_MASS_STORAGE, USB_CLASS_PRINTER, VENDOR_BROTHER,
    build_usb_device_key,
};
use nusb::{
    Device, DeviceId, DeviceInfo, Endpoint, Interface,
    descriptors::TransferType,
    hotplug::HotplugEvent,
    transfer::{
        Buffer, Bulk, ControlIn, ControlOut, ControlType, Direction, In, Out, Recipient,
        TransferError,
    },
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{sync::mpsc, time::Instant};

const LOCATION_WARNING_NO_SERIAL: &str = "无序列号，换口将变地址";
const MAX_BULK_CHUNK: usize = 16 * 1024;

#[derive(Debug, Default)]
pub struct LinuxUsbBackend;

impl LinuxUsbBackend {
    pub fn new() -> Self {
        Self
    }
}

impl UsbBackend for LinuxUsbBackend {
    fn enumerate(&self) -> BoxFuture<'_, UsbResult<Vec<UsbDeviceSummary>>> {
        Box::pin(async {
            let devices = nusb::list_devices().await.map_err(map_nusb_error)?;
            let mut out = Vec::new();
            for info in devices {
                if let Some(summary) = summarize_device(&info) {
                    out.push(summary);
                }
            }
            Ok(out)
        })
    }

    fn open_exclusive<'a>(
        &'a self,
        device_key: &'a str,
    ) -> BoxFuture<'a, UsbResult<Box<dyn UsbDeviceHandle>>> {
        Box::pin(async move {
            let devices = nusb::list_devices().await.map_err(map_nusb_error)?;
            let mut matched: Option<(DeviceInfo, UsbDeviceSummary)> = None;
            for info in devices {
                if let Some(summary) = summarize_device(&info)
                    && summary.device_key == device_key
                {
                    matched = Some((info, summary));
                    break;
                }
            }
            let (info, mut summary) = matched.ok_or(UsbError::NotFound)?;
            if !passes_hardware_gate(summary.vid, summary.interface_class)
                || summary.interface_class != USB_CLASS_PRINTER
            {
                return Err(UsbError::NotWhitelisted);
            }

            let device = info.open().await.map_err(map_nusb_error)?;
            let iface_num = summary.interface_number;
            let interface = device
                .detach_and_claim_interface(iface_num)
                .await
                .map_err(map_nusb_error)?;

            let (ep_out_addr, ep_in_addr, alt_setting) = find_bulk_endpoints(&interface)?;
            let ep_out = interface
                .endpoint::<Bulk, Out>(ep_out_addr)
                .map_err(map_nusb_error)?;
            let ep_in = match ep_in_addr {
                Some(addr) => Some(
                    interface
                        .endpoint::<Bulk, In>(addr)
                        .map_err(map_nusb_error)?,
                ),
                None => None,
            };

            let mut handle = LinuxUsbHandle {
                summary: summary.clone(),
                device,
                interface,
                iface_num,
                alt_setting,
                ep_out,
                ep_in,
            };

            // Refresh IEEE-1284 Device ID via EP0 if sysfs did not expose it before open.
            if summary.ieee1284_id.is_none()
                && let Ok(id) = handle.read_device_id(Duration::from_secs(2)).await
                && !id.is_empty()
            {
                summary.ieee1284_id = Some(id);
                handle.summary = summary;
            }

            Ok(Box::new(handle) as Box<dyn UsbDeviceHandle>)
        })
    }

    fn subscribe_hotplug(&self) -> UsbResult<mpsc::UnboundedReceiver<UsbHotplugEvent>> {
        let mut watch = nusb::watch_devices().map_err(map_nusb_error)?;
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut known: HashMap<DeviceId, String> = HashMap::new();
            if let Ok(initial) = nusb::list_devices().await {
                for info in initial {
                    if let Some(summary) = summarize_device(&info) {
                        known.insert(info.id(), summary.device_key);
                    }
                }
            }
            while let Some(event) = watch.next().await {
                match event {
                    HotplugEvent::Connected(info) => {
                        if let Some(summary) = summarize_device(&info) {
                            known.insert(info.id(), summary.device_key.clone());
                            if tx
                                .send(UsbHotplugEvent::Attached(Box::new(summary)))
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                    HotplugEvent::Disconnected(id) => {
                        if let Some(device_key) = known.remove(&id)
                            && tx.send(UsbHotplugEvent::Detached { device_key }).is_err()
                        {
                            break;
                        }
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
        Box::pin(async move {
            let list = self.enumerate().await?;
            let dev = list
                .iter()
                .find(|d| d.device_key == device_key)
                .cloned()
                .ok_or(UsbError::NotFound)?;
            if dev.vid != VENDOR_BROTHER || dev.interface_class != USB_CLASS_MASS_STORAGE {
                return Err(UsbError::NotWhitelisted);
            }
            let snapshot =
                EditorLiteSnapshot::capture(&list, device_key).ok_or(UsbError::NotFound)?;
            let mount = dev
                .mount_path
                .ok_or(UsbError::Io("未挂载存储卷，请切换机身开关".into()))?;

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
                            "精简模式切换后无法唯一确认目标设备，未自动加入已选，请重新运行 lp-agent setup device={device_key} reason={reason}"
                        );
                        return Ok(None);
                    }
                    EditorLiteMatchResult::Pending => {}
                }
            }
            let final_list = self.enumerate().await.unwrap_or_default();
            if !final_list.iter().any(|d| d.device_key == device_key) {
                agent_warn!(
                    "usb",
                    "精简模式设备已退出但未能唯一对应新设备，未自动加入已选，请重新运行 lp-agent setup device={device_key}"
                );
                return Ok(None);
            }
            Err(UsbError::Timeout)
        })
    }
}

struct LinuxUsbHandle {
    summary: UsbDeviceSummary,
    device: Device,
    interface: Interface,
    iface_num: u8,
    alt_setting: u8,
    ep_out: Endpoint<Bulk, Out>,
    ep_in: Option<Endpoint<Bulk, In>>,
}

impl UsbDeviceHandle for LinuxUsbHandle {
    fn summary(&self) -> &UsbDeviceSummary {
        &self.summary
    }

    fn bulk_write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<usize>> {
        Box::pin(async move {
            if data.is_empty() {
                return Ok(0);
            }
            let chunk = &data[..data.len().min(MAX_BULK_CHUNK)];
            self.ep_out.submit(Buffer::from(chunk.to_vec()));
            match tokio::time::timeout(timeout, self.ep_out.next_complete()).await {
                Ok(completion) => {
                    completion.status.map_err(map_transfer_error)?;
                    Ok(completion.actual_len)
                }
                Err(_) => {
                    self.ep_out.cancel_all();
                    let _ = tokio::time::timeout(
                        Duration::from_millis(500),
                        self.ep_out.next_complete(),
                    )
                    .await;
                    Err(UsbError::Timeout)
                }
            }
        })
    }

    fn bulk_read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Vec<u8>>> {
        Box::pin(async move {
            let Some(ep_in) = self.ep_in.as_mut() else {
                return Err(UsbError::Unsupported("设备无批量读端点"));
            };
            let mps = ep_in.max_packet_size().max(1);
            let req = max_len.max(1);
            let aligned = req.div_ceil(mps) * mps;
            ep_in.submit(Buffer::new(aligned));
            match tokio::time::timeout(timeout, ep_in.next_complete()).await {
                Ok(completion) => {
                    completion.status.map_err(map_transfer_error)?;
                    let mut bytes = completion.buffer.into_vec();
                    bytes.truncate(completion.actual_len);
                    Ok(bytes)
                }
                Err(_) => {
                    ep_in.cancel_all();
                    let _ = tokio::time::timeout(Duration::from_millis(500), ep_in.next_complete())
                        .await;
                    Err(UsbError::Timeout)
                }
            }
        })
    }

    fn control_transfer<'a>(
        &'a mut self,
        req: ControlRequest,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Vec<u8>>> {
        Box::pin(async move {
            req.validate_for_vendor(self.summary.vid)?;
            match req {
                ControlRequest::PrinterGetDeviceId { max_len } => {
                    let w_index = (u16::from(self.iface_num) << 8) | u16::from(self.alt_setting);
                    self.interface
                        .control_in(
                            ControlIn {
                                control_type: ControlType::Class,
                                recipient: Recipient::Interface,
                                request: 0x00,
                                value: 0,
                                index: w_index,
                                length: max_len,
                            },
                            timeout,
                        )
                        .await
                        .map_err(map_transfer_error)
                }
                ControlRequest::PrinterGetPortStatus => self
                    .interface
                    .control_in(
                        ControlIn {
                            control_type: ControlType::Class,
                            recipient: Recipient::Interface,
                            request: 0x01,
                            value: 0,
                            index: u16::from(self.iface_num),
                            length: 1,
                        },
                        timeout,
                    )
                    .await
                    .map_err(map_transfer_error),
                ControlRequest::PrinterSoftReset => {
                    self.interface
                        .control_out(
                            ControlOut {
                                control_type: ControlType::Class,
                                recipient: Recipient::Interface,
                                request: 0x02,
                                value: 0,
                                index: u16::from(self.iface_num),
                                data: &[],
                            },
                            timeout,
                        )
                        .await
                        .map_err(map_transfer_error)?;
                    Ok(Vec::new())
                }
                ControlRequest::EpsonVendorGet {
                    request,
                    value,
                    length,
                    recipient,
                } => {
                    let nusb_recipient = match recipient {
                        EpsonEp0Recipient::Interface => Recipient::Interface,
                        EpsonEp0Recipient::Device => Recipient::Device,
                    };
                    let index = match recipient {
                        EpsonEp0Recipient::Interface => u16::from(self.iface_num),
                        EpsonEp0Recipient::Device => 0,
                    };
                    self.interface
                        .control_in(
                            ControlIn {
                                control_type: ControlType::Vendor,
                                recipient: nusb_recipient,
                                request,
                                value,
                                index,
                                length,
                            },
                            timeout,
                        )
                        .await
                        .map_err(map_transfer_error)
                }
            }
        })
    }

    fn read_device_id<'a>(&'a mut self, timeout: Duration) -> BoxFuture<'a, UsbResult<String>> {
        Box::pin(async move {
            let raw = self
                .control_transfer(
                    ControlRequest::PrinterGetDeviceId {
                        max_len: MAX_IEEE1284_BUFFER.min(1024) as u16,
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
            let LinuxUsbHandle {
                device,
                interface,
                iface_num,
                ep_out,
                ep_in,
                ..
            } = *self;
            drop(ep_out);
            drop(ep_in);
            let _ = interface.release().await;
            let _ = device.attach_kernel_driver(iface_num);
            Ok(())
        })
    }
}

fn summarize_device(info: &DeviceInfo) -> Option<UsbDeviceSummary> {
    let vid = info.vendor_id();
    let pid = info.product_id();

    let (iface_class, iface_num) = info
        .interfaces()
        .find_map(|iface| {
            let class = iface.class();
            passes_hardware_gate(vid, class).then_some((class, iface.interface_number()))
        })
        .or_else(|| {
            let class = info.class();
            passes_hardware_gate(vid, class).then_some((class, 0))
        })?;

    let port_path = format_port_path(info);
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let (device_key, used_fallback) =
        build_usb_device_key(vid, pid, serial.as_deref(), port_path.as_deref());

    let sysfs_path = info.sysfs_path();
    let ieee1284_id = if iface_class == USB_CLASS_PRINTER {
        read_sysfs_ieee1284_id(sysfs_path)
    } else {
        None
    };
    let mount_path = if vid == VENDOR_BROTHER && iface_class == USB_CLASS_MASS_STORAGE {
        find_linux_usb_mount_path(sysfs_path)
    } else {
        None
    };

    Some(UsbDeviceSummary {
        device_key,
        vid,
        pid,
        interface_class: iface_class,
        interface_number: iface_num,
        serial,
        port_path,
        container_id: None,
        location_warning: used_fallback.then(|| LOCATION_WARNING_NO_SERIAL.to_owned()),
        manufacturer_string: info.manufacturer_string().map(str::to_owned),
        product_string: info.product_string().map(str::to_owned),
        ieee1284_id,
        hardware_id: None,
        mount_path,
    })
}

fn format_port_path(info: &DeviceInfo) -> Option<String> {
    let chain = info.port_chain();
    if chain.is_empty() {
        return Some(format!("{}-{}", info.busnum(), info.device_address()));
    }
    let joined: Vec<String> = chain.iter().map(u8::to_string).collect();
    Some(format!("{}-{}", info.busnum(), joined.join(".")))
}

fn find_bulk_endpoints(interface: &Interface) -> UsbResult<(u8, Option<u8>, u8)> {
    let desc = interface
        .descriptor()
        .ok_or_else(|| UsbError::Io("无法读取接口描述符".into()))?;
    let mut ep_out = None;
    let mut ep_in = None;
    for ep in desc.endpoints() {
        if ep.transfer_type() == TransferType::Bulk {
            match ep.direction() {
                Direction::Out if ep_out.is_none() => ep_out = Some(ep.address()),
                Direction::In if ep_in.is_none() => ep_in = Some(ep.address()),
                _ => {}
            }
        }
    }
    let out = ep_out.ok_or(UsbError::Unsupported("设备无批量写端点"))?;
    Ok((out, ep_in, desc.alternate_setting()))
}

/// Reads the cached IEEE-1284 Device ID from `/sys/class/usbmisc/lp*/device/ieee1284_id`
/// for the matching USB sysfs device path without claiming the interface or disrupting `usblp`.
fn read_sysfs_ieee1284_id(usb_sysfs: &Path) -> Option<String> {
    let canonical_usb = fs::canonicalize(usb_sysfs).ok()?;
    let usbmisc = fs::read_dir("/sys/class/usbmisc").ok()?;
    for entry in usbmisc.flatten() {
        let lp_dev = entry.path().join("device");
        let Ok(canonical_lp) = fs::canonicalize(&lp_dev) else {
            continue;
        };
        if canonical_lp.starts_with(&canonical_usb)
            && let Ok(raw) = fs::read_to_string(lp_dev.join("ieee1284_id"))
        {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Locates a mounted filesystem path belonging to the given USB Mass Storage sysfs device.
fn find_linux_usb_mount_path(usb_sysfs: &Path) -> Option<PathBuf> {
    let canonical_usb = fs::canonicalize(usb_sysfs).ok()?;
    let blocks = fs::read_dir("/sys/block").ok()?;
    let mut matching_dev_prefixes = Vec::new();
    for entry in blocks.flatten() {
        let dev_link = entry.path().join("device");
        let Ok(canonical_blk) = fs::canonicalize(&dev_link) else {
            continue;
        };
        if canonical_blk.starts_with(&canonical_usb)
            && let Some(name) = entry.file_name().to_str()
        {
            matching_dev_prefixes.push(format!("/dev/{name}"));
        }
    }
    if matching_dev_prefixes.is_empty() {
        return None;
    }
    let mounts = fs::read_to_string("/proc/mounts").ok()?;
    for line in mounts.lines() {
        let mut fields = line.split_whitespace();
        let Some(dev) = fields.next() else { continue };
        let Some(mountpoint) = fields.next() else {
            continue;
        };
        if matching_dev_prefixes
            .iter()
            .any(|prefix| dev == prefix || dev.starts_with(prefix))
        {
            let unescaped = mountpoint.replace("\\040", " ");
            return Some(PathBuf::from(unescaped));
        }
    }
    None
}

fn map_nusb_error(err: nusb::Error) -> UsbError {
    match err.kind() {
        nusb::ErrorKind::NotFound => UsbError::NotFound,
        nusb::ErrorKind::PermissionDenied => UsbError::PermissionDenied,
        nusb::ErrorKind::Busy => UsbError::Busy,
        nusb::ErrorKind::Disconnected => UsbError::Detached,
        nusb::ErrorKind::Unsupported => UsbError::Unsupported("当前设备不支持该操作"),
        _ => UsbError::Io(err.to_string()),
    }
}

fn map_transfer_error(err: TransferError) -> UsbError {
    match err {
        TransferError::Cancelled => UsbError::Timeout,
        TransferError::Stall => UsbError::Stall,
        TransferError::Disconnected => UsbError::Detached,
        other => UsbError::Io(other.to_string()),
    }
}
