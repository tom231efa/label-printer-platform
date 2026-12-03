//! Programmable in-memory USB simulator for automated tests and local demonstrations.
//!
//! Supports scripted status sequences, detach injection, timeouts, short writes, reply delays,
//! sticky/coalesced packets, split frames, stale pre-probe packets, and Editor Lite switching.

use crate::{
    identify::{UsbDeviceSummary, passes_hardware_gate},
    usb::{
        BoxFuture, ControlRequest, UsbBackend, UsbDeviceHandle, UsbError, UsbHotplugEvent,
        UsbResult,
    },
};
use lp_agent_proto::{
    EpsonEp0Recipient, USB_CLASS_MASS_STORAGE, USB_CLASS_PRINTER, VENDOR_BROTHER, VENDOR_EPSON,
    build_usb_device_key,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;

/// One scripted response returned by a simulated bulk IN read.
#[derive(Debug, Clone)]
pub enum BulkReadStep {
    Bytes { data: Vec<u8>, delay: Duration },
    Timeout,
    Detached,
    IoError(String),
}

/// One scripted behavior applied to a simulated bulk OUT write.
#[derive(Debug, Clone)]
pub enum BulkWriteRule {
    /// Accept all bytes (optionally after `delay`).
    Accept {
        delay: Duration,
    },
    /// Simulate a short write accepting at most `max_bytes` per call (0 triggers ShortWrite).
    Short {
        max_bytes: usize,
    },
    Timeout,
    Detached,
    IoError(String),
}

/// Scripted behavior for an Epson EP0 control transfer.
#[derive(Debug, Clone)]
pub enum ControlStep {
    Reply { data: Vec<u8>, delay: Duration },
    Stall,
    Timeout,
    Detached,
}

/// Programmable state of one virtual USB device.
#[derive(Debug, Clone)]
pub struct MockUsbDevice {
    pub summary: UsbDeviceSummary,
    pub opened: bool,
    /// Stale packets sitting in the Bulk-IN FIFO before the current open handle writes anything.
    pub stale_bulk_reads: VecDeque<BulkReadStep>,
    pub bulk_reads: VecDeque<BulkReadStep>,
    pub bulk_writes: VecDeque<BulkWriteRule>,
    pub written_chunks: Vec<Vec<u8>>,
    pub status_replies: VecDeque<ControlStep>,
    pub fallback_status: Option<Vec<u8>>,
    pub port_status_replies: VecDeque<ControlStep>,
    pub ownership_replies: VecDeque<ControlStep>,
    pub soft_reset_replies: VecDeque<ControlStep>,
    pub expected_ep0_recipient: Option<EpsonEp0Recipient>,
    pub observed_controls: Vec<ControlRequest>,
    pub ownership_held: bool,
    pub ownership_released_count: usize,
    pub editor_lite_switch_target: Option<Box<MockUsbDevice>>,
}

impl MockUsbDevice {
    pub fn new(summary: UsbDeviceSummary) -> Self {
        Self {
            summary,
            opened: false,
            stale_bulk_reads: VecDeque::new(),
            bulk_reads: VecDeque::new(),
            bulk_writes: VecDeque::new(),
            written_chunks: Vec::new(),
            status_replies: VecDeque::new(),
            fallback_status: None,
            port_status_replies: VecDeque::new(),
            ownership_replies: VecDeque::new(),
            soft_reset_replies: VecDeque::new(),
            expected_ep0_recipient: None,
            observed_controls: Vec::new(),
            ownership_held: false,
            ownership_released_count: 0,
            editor_lite_switch_target: None,
        }
    }

    /// Creates a simulated `Brother PT-P950NW` USB Printer Class device.
    pub fn brother_pt_p950nw(serial: &str) -> Self {
        let (device_key, _) =
            build_usb_device_key(VENDOR_BROTHER, 0x2086, Some(serial), Some("1-1"));
        Self::new(UsbDeviceSummary {
            device_key,
            vid: VENDOR_BROTHER,
            pid: 0x2086,
            interface_class: USB_CLASS_PRINTER,
            interface_number: 0,
            serial: Some(serial.to_owned()),
            port_path: Some("1-1".into()),
            container_id: None,
            location_warning: None,
            manufacturer_string: Some("Brother".into()),
            product_string: Some("PT-P950NW".into()),
            ieee1284_id: Some("MFG:Brother;CMD:PT-CBP;MDL:PT-P950;CLS:PRINTER;".into()),
            hardware_id: None,
            mount_path: None,
        })
    }

    /// Creates a simulated `Brother PT-P750W` currently in Editor Lite (Mass Storage) mode.
    pub fn brother_editor_lite(serial: &str) -> Self {
        let (device_key, _) =
            build_usb_device_key(VENDOR_BROTHER, 0x2065, Some(serial), Some("1-3"));
        let (target_key, _) =
            build_usb_device_key(VENDOR_BROTHER, 0x2062, Some(serial), Some("1-3"));
        let mut dev = Self::new(UsbDeviceSummary {
            device_key,
            vid: VENDOR_BROTHER,
            pid: 0x2065,
            interface_class: USB_CLASS_MASS_STORAGE,
            interface_number: 0,
            serial: Some(serial.to_owned()),
            port_path: Some("1-3".into()),
            container_id: None,
            location_warning: None,
            manufacturer_string: Some("Brother".into()),
            product_string: Some("PT-P750W".into()),
            ieee1284_id: None,
            hardware_id: None,
            mount_path: None,
        });
        dev.editor_lite_switch_target = Some(Box::new(Self::new(UsbDeviceSummary {
            device_key: target_key,
            vid: VENDOR_BROTHER,
            pid: 0x2062,
            interface_class: USB_CLASS_PRINTER,
            interface_number: 0,
            serial: Some(serial.to_owned()),
            port_path: Some("1-3".into()),
            container_id: None,
            location_warning: None,
            manufacturer_string: Some("Brother".into()),
            product_string: Some("PT-P750W".into()),
            ieee1284_id: Some("MFG:Brother;MDL:PT-P750W;CLS:PRINTER;".into()),
            hardware_id: None,
            mount_path: None,
        })));
        dev
    }

    /// Creates a simulated `Epson LW-Z5000` (78-byte status, EP0 ownership lock).
    pub fn epson_lw_z5000(serial: &str) -> Self {
        let (device_key, _) = build_usb_device_key(VENDOR_EPSON, 0x0705, Some(serial), Some("1-2"));
        let mut dev = Self::new(UsbDeviceSummary {
            device_key,
            vid: VENDOR_EPSON,
            pid: 0x0705,
            interface_class: USB_CLASS_PRINTER,
            interface_number: 0,
            serial: Some(serial.to_owned()),
            port_path: Some("1-2".into()),
            container_id: None,
            location_warning: None,
            manufacturer_string: Some("EPSON".into()),
            product_string: Some("LW-Z5000".into()),
            ieee1284_id: Some("MFG:EPSON;CMD:ESCPL2;MDL:LW-Z5000;CLS:PRINTER;".into()),
            hardware_id: Some("USBPRINT\\EPSONLW-Z50000014".into()),
            mount_path: None,
        });
        dev.fallback_status = Some(epson_status_78b(0, 0, 5, 0, 0));
        dev
    }

    /// Creates a simulated `Epson LW-700` (8-byte status, no PP counter, STALL on 0x02/0x03).
    pub fn epson_lw_700(serial: &str) -> Self {
        let (device_key, _) = build_usb_device_key(VENDOR_EPSON, 0x0705, Some(serial), Some("1-4"));
        let mut dev = Self::new(UsbDeviceSummary {
            device_key,
            vid: VENDOR_EPSON,
            pid: 0x0705,
            interface_class: USB_CLASS_PRINTER,
            interface_number: 0,
            serial: Some(serial.to_owned()),
            port_path: Some("1-4".into()),
            container_id: None,
            location_warning: None,
            manufacturer_string: Some("EPSON".into()),
            product_string: Some("LW-700".into()),
            ieee1284_id: Some("MFG:EPSON;CMD:ESCPL2;MDL:LW-700;CLS:PRINTER;".into()),
            hardware_id: Some("USBPRINT\\EPSONLW-700BD92".into()),
            mount_path: None,
        });
        dev.fallback_status = Some(epson_status_8b(0, 0, 5, 0));
        dev
    }

    pub fn push_stale_bulk_read(&mut self, data: Vec<u8>) -> &mut Self {
        self.stale_bulk_reads.push_back(BulkReadStep::Bytes {
            data,
            delay: Duration::ZERO,
        });
        self
    }

    pub fn push_bulk_read(&mut self, data: Vec<u8>) -> &mut Self {
        self.bulk_reads.push_back(BulkReadStep::Bytes {
            data,
            delay: Duration::ZERO,
        });
        self
    }

    pub fn push_bulk_read_step(&mut self, step: BulkReadStep) -> &mut Self {
        self.bulk_reads.push_back(step);
        self
    }

    pub fn push_bulk_write_rule(&mut self, rule: BulkWriteRule) -> &mut Self {
        self.bulk_writes.push_back(rule);
        self
    }

    pub fn push_status_reply(&mut self, data: Vec<u8>) -> &mut Self {
        self.status_replies.push_back(ControlStep::Reply {
            data,
            delay: Duration::ZERO,
        });
        self
    }

    pub fn push_status_step(&mut self, step: ControlStep) -> &mut Self {
        self.status_replies.push_back(step);
        self
    }
}

/// Helper to build a valid 32-byte Brother status block for tests.
pub fn brother_status_frame(
    model_code: u8,
    width_code: u8,
    media_type: u8,
    state_type: u8,
    phase_type: u8,
    error_1: u8,
    error_2: u8,
) -> Vec<u8> {
    let mut frame = vec![0u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = 0x30;
    frame[4] = model_code;
    frame[8] = error_1;
    frame[9] = error_2;
    frame[10] = width_code;
    frame[11] = media_type;
    frame[18] = state_type;
    frame[19] = phase_type;
    frame[24] = 0x01;
    frame[25] = 0x08;
    frame
}

/// Helper to build a valid 78-byte Epson status block for tests.
pub fn epson_status_78b(st: u8, er: u8, tw: u8, tr: u8, pp: u16) -> Vec<u8> {
    let mut frame = vec![0u8; 78];
    frame[0] = 78;
    frame[1] = st;
    frame[2] = er;
    frame[3] = tw;
    frame[4] = tr;
    let [hi, lo] = pp.to_be_bytes();
    frame[12] = hi;
    frame[13] = lo;
    frame
}

/// Helper to build a valid 8-byte Epson status block for tests.
pub fn epson_status_8b(st: u8, er: u8, tw: u8, tr: u8) -> Vec<u8> {
    vec![8, st, er, tw, tr, 0, 0, 0]
}

#[derive(Default)]
struct MockBusState {
    devices: HashMap<String, MockUsbDevice>,
    subscribers: Vec<mpsc::UnboundedSender<UsbHotplugEvent>>,
}

/// Thread-safe programmable in-memory USB backend.
#[derive(Clone, Default)]
pub struct MockUsbBackend {
    state: Arc<Mutex<MockBusState>>,
}

impl MockUsbBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attaches a device to the simulated bus and notifies hotplug subscribers if whitelisted.
    pub fn attach(&self, device: MockUsbDevice) {
        let mut bus = self.state.lock().expect("mock bus lock");
        let summary = device.summary.clone();
        let notify = passes_hardware_gate(summary.vid, summary.interface_class);
        bus.devices.insert(summary.device_key.clone(), device);
        if notify {
            bus.subscribers.retain(|tx| {
                tx.send(UsbHotplugEvent::Attached(Box::new(summary.clone())))
                    .is_ok()
            });
        }
    }

    /// Detaches a device from the simulated bus and notifies hotplug subscribers.
    pub fn detach(&self, device_key: &str) {
        let mut bus = self.state.lock().expect("mock bus lock");
        if let Some(dev) = bus.devices.remove(device_key)
            && passes_hardware_gate(dev.summary.vid, dev.summary.interface_class)
        {
            bus.subscribers.retain(|tx| {
                tx.send(UsbHotplugEvent::Detached {
                    device_key: device_key.to_owned(),
                })
                .is_ok()
            });
        }
    }

    /// Mutates a mock device in place (for scripting mid-operation changes in tests).
    pub fn with_device<R>(
        &self,
        device_key: &str,
        f: impl FnOnce(&mut MockUsbDevice) -> R,
    ) -> Option<R> {
        let mut bus = self.state.lock().expect("mock bus lock");
        bus.devices.get_mut(device_key).map(f)
    }

    /// Reads recorded written bytes concatenated for assertions.
    pub fn written_bytes(&self, device_key: &str) -> Vec<u8> {
        let bus = self.state.lock().expect("mock bus lock");
        bus.devices
            .get(device_key)
            .map(|d| d.written_chunks.concat())
            .unwrap_or_default()
    }
}

impl UsbBackend for MockUsbBackend {
    fn enumerate(&self) -> BoxFuture<'_, UsbResult<Vec<UsbDeviceSummary>>> {
        Box::pin(async {
            let bus = self.state.lock().expect("mock bus lock");
            let mut list: Vec<UsbDeviceSummary> = bus
                .devices
                .values()
                .filter(|d| passes_hardware_gate(d.summary.vid, d.summary.interface_class))
                .map(|d| d.summary.clone())
                .collect();
            list.sort_by(|a, b| a.device_key.cmp(&b.device_key));
            Ok(list)
        })
    }

    fn open_exclusive<'a>(
        &'a self,
        device_key: &'a str,
    ) -> BoxFuture<'a, UsbResult<Box<dyn UsbDeviceHandle>>> {
        let key = device_key.to_owned();
        Box::pin(async move {
            let summary = {
                let mut bus = self.state.lock().expect("mock bus lock");
                let dev = bus.devices.get_mut(&key).ok_or(UsbError::NotFound)?;
                if !passes_hardware_gate(dev.summary.vid, dev.summary.interface_class)
                    || dev.summary.interface_class != USB_CLASS_PRINTER
                {
                    return Err(UsbError::NotWhitelisted);
                }
                if dev.opened {
                    return Err(UsbError::Busy);
                }
                dev.opened = true;
                dev.summary.clone()
            };
            Ok(Box::new(MockUsbHandle {
                summary,
                state: self.state.clone(),
                closed: false,
                has_written: false,
            }) as Box<dyn UsbDeviceHandle>)
        })
    }

    fn subscribe_hotplug(&self) -> UsbResult<mpsc::UnboundedReceiver<UsbHotplugEvent>> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.state
            .lock()
            .expect("mock bus lock")
            .subscribers
            .push(tx);
        Ok(rx)
    }

    fn switch_editor_lite<'a>(
        &'a self,
        device_key: &'a str,
        _timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Option<String>>> {
        let key = device_key.to_owned();
        Box::pin(async move {
            let before = self.enumerate().await?;
            let snapshot =
                crate::usb::editor_lite_match::EditorLiteSnapshot::capture(&before, &key)
                    .ok_or(UsbError::NotFound)?;
            let replacement = {
                let bus = self.state.lock().expect("mock bus lock");
                let dev = bus.devices.get(&key).ok_or(UsbError::NotFound)?;
                if dev.summary.vid != VENDOR_BROTHER
                    || dev.summary.interface_class != USB_CLASS_MASS_STORAGE
                {
                    return Err(UsbError::NotWhitelisted);
                }
                dev.editor_lite_switch_target.clone().map(|b| *b)
            };
            self.detach(&key);
            if let Some(target) = replacement {
                self.attach(target);
            }
            let after = self.enumerate().await?;
            match crate::usb::editor_lite_match::match_switched_brother_printer(&snapshot, &after) {
                crate::usb::editor_lite_match::EditorLiteMatchResult::Matched(new_key) => {
                    Ok(Some(new_key))
                }
                crate::usb::editor_lite_match::EditorLiteMatchResult::Ambiguous(_)
                | crate::usb::editor_lite_match::EditorLiteMatchResult::Pending => Ok(None),
            }
        })
    }
}

struct MockUsbHandle {
    summary: UsbDeviceSummary,
    state: Arc<Mutex<MockBusState>>,
    closed: bool,
    has_written: bool,
}

impl Drop for MockUsbHandle {
    fn drop(&mut self) {
        if !self.closed {
            let mut bus = self.state.lock().expect("mock bus lock");
            if let Some(dev) = bus.devices.get_mut(&self.summary.device_key) {
                dev.opened = false;
            }
        }
    }
}

impl UsbDeviceHandle for MockUsbHandle {
    fn summary(&self) -> &UsbDeviceSummary {
        &self.summary
    }

    fn bulk_write<'a>(
        &'a mut self,
        data: &'a [u8],
        _timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<usize>> {
        Box::pin(async move {
            let rule = {
                let mut bus = self.state.lock().expect("mock bus lock");
                let dev = bus
                    .devices
                    .get_mut(&self.summary.device_key)
                    .ok_or(UsbError::Detached)?;
                dev.bulk_writes
                    .pop_front()
                    .unwrap_or(BulkWriteRule::Accept {
                        delay: Duration::ZERO,
                    })
            };
            match rule {
                BulkWriteRule::Accept { delay } => {
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let mut bus = self.state.lock().expect("mock bus lock");
                    let dev = bus
                        .devices
                        .get_mut(&self.summary.device_key)
                        .ok_or(UsbError::Detached)?;
                    dev.written_chunks.push(data.to_vec());
                    self.has_written = true;
                    Ok(data.len())
                }
                BulkWriteRule::Short { max_bytes } => {
                    let count = data.len().min(max_bytes);
                    let mut bus = self.state.lock().expect("mock bus lock");
                    let dev = bus
                        .devices
                        .get_mut(&self.summary.device_key)
                        .ok_or(UsbError::Detached)?;
                    if count > 0 {
                        dev.written_chunks.push(data[..count].to_vec());
                        self.has_written = true;
                    }
                    Ok(count)
                }
                BulkWriteRule::Timeout => Err(UsbError::Timeout),
                BulkWriteRule::Detached => Err(UsbError::Detached),
                BulkWriteRule::IoError(msg) => Err(UsbError::Io(msg)),
            }
        })
    }

    fn bulk_read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Vec<u8>>> {
        Box::pin(async move {
            let (step, from_stale) = {
                let mut bus = self.state.lock().expect("mock bus lock");
                let dev = bus
                    .devices
                    .get_mut(&self.summary.device_key)
                    .ok_or(UsbError::Detached)?;
                if !self.has_written {
                    (dev.stale_bulk_reads.pop_front(), true)
                } else if let Some(stale) = dev.stale_bulk_reads.pop_front() {
                    (Some(stale), true)
                } else {
                    (dev.bulk_reads.pop_front(), false)
                }
            };
            let Some(step) = step else {
                return Err(UsbError::Timeout);
            };
            match step {
                BulkReadStep::Bytes { data, delay } => {
                    if delay > timeout {
                        tokio::time::sleep(timeout).await;
                        return Err(UsbError::Timeout);
                    }
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let mut bus = self.state.lock().expect("mock bus lock");
                    let dev = bus
                        .devices
                        .get_mut(&self.summary.device_key)
                        .ok_or(UsbError::Detached)?;
                    if data.len() > max_len {
                        let remainder = data[max_len..].to_vec();
                        let queue = if from_stale {
                            &mut dev.stale_bulk_reads
                        } else {
                            &mut dev.bulk_reads
                        };
                        queue.push_front(BulkReadStep::Bytes {
                            data: remainder,
                            delay: Duration::ZERO,
                        });
                        Ok(data[..max_len].to_vec())
                    } else {
                        Ok(data)
                    }
                }
                BulkReadStep::Timeout => Err(UsbError::Timeout),
                BulkReadStep::Detached => Err(UsbError::Detached),
                BulkReadStep::IoError(msg) => Err(UsbError::Io(msg)),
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
            let step = {
                let mut bus = self.state.lock().expect("mock bus lock");
                let dev = bus
                    .devices
                    .get_mut(&self.summary.device_key)
                    .ok_or(UsbError::Detached)?;
                dev.observed_controls.push(req);
                match req {
                    ControlRequest::PrinterGetDeviceId { .. } => {
                        let raw = dev.summary.ieee1284_id.clone().unwrap_or_default();
                        let mut framed = Vec::with_capacity(2 + raw.len());
                        framed.extend_from_slice(&((2 + raw.len()) as u16).to_be_bytes());
                        framed.extend_from_slice(raw.as_bytes());
                        ControlStep::Reply {
                            data: framed,
                            delay: Duration::ZERO,
                        }
                    }
                    ControlRequest::PrinterGetPortStatus => dev
                        .port_status_replies
                        .pop_front()
                        .unwrap_or(ControlStep::Reply {
                            data: vec![0x10],
                            delay: Duration::ZERO,
                        }),
                    ControlRequest::PrinterSoftReset => dev
                        .soft_reset_replies
                        .pop_front()
                        .unwrap_or(ControlStep::Reply {
                            data: Vec::new(),
                            delay: Duration::ZERO,
                        }),
                    ControlRequest::EpsonVendorGet {
                        request,
                        length,
                        recipient,
                        ..
                    } => {
                        if let Some(expected) = dev.expected_ep0_recipient
                            && expected != recipient
                        {
                            return Err(UsbError::Stall);
                        }
                        match request {
                            0x01 => dev
                                .status_replies
                                .pop_front()
                                .or_else(|| {
                                    dev.fallback_status.clone().map(|mut data| {
                                        data.truncate(usize::from(length));
                                        ControlStep::Reply {
                                            data,
                                            delay: Duration::ZERO,
                                        }
                                    })
                                })
                                .unwrap_or(ControlStep::Timeout),
                            0x02..=0x04 => {
                                if let Some(custom) = dev.ownership_replies.pop_front() {
                                    if matches!(
                                        &custom,
                                        ControlStep::Reply { data, .. } if request == 0x03 && data.get(1) == Some(&0)
                                    ) {
                                        dev.ownership_held = false;
                                        dev.ownership_released_count += 1;
                                    }
                                    custom
                                } else {
                                    if request == 0x02 {
                                        dev.ownership_held = true;
                                    } else if request == 0x03 {
                                        dev.ownership_held = false;
                                        dev.ownership_released_count += 1;
                                    }
                                    ControlStep::Reply {
                                        data: vec![request, 0x00, 0x00],
                                        delay: Duration::ZERO,
                                    }
                                }
                            }
                            _ => return Err(UsbError::NotWhitelisted),
                        }
                    }
                }
            };
            match step {
                ControlStep::Reply { data, delay } => {
                    if delay > timeout {
                        tokio::time::sleep(timeout).await;
                        return Err(UsbError::Timeout);
                    }
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    Ok(data)
                }
                ControlStep::Stall => Err(UsbError::Stall),
                ControlStep::Timeout => Err(UsbError::Timeout),
                ControlStep::Detached => Err(UsbError::Detached),
            }
        })
    }

    fn read_device_id<'a>(&'a mut self, timeout: Duration) -> BoxFuture<'a, UsbResult<String>> {
        Box::pin(async move {
            let raw = self
                .control_transfer(
                    ControlRequest::PrinterGetDeviceId { max_len: 1024 },
                    timeout,
                )
                .await?;
            crate::identify::parse_ieee1284_bytes(&raw)
                .map(|id| id.raw)
                .ok_or_else(|| UsbError::Io("无法解析设备标识串".into()))
        })
    }

    fn close(mut self: Box<Self>) -> BoxFuture<'static, UsbResult<()>> {
        Box::pin(async move {
            let mut bus = self.state.lock().expect("mock bus lock");
            if let Some(dev) = bus.devices.get_mut(&self.summary.device_key) {
                dev.opened = false;
            }
            self.closed = true;
            Ok(())
        })
    }
}
