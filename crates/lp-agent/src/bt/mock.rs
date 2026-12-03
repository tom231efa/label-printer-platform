//! Scriptable in-memory mock Bluetooth Classic backend for deterministic unit and integration tests.

use crate::{
    bt::{
        BtAdapterInfo, BtClassicBackend, BtClassicDeviceSummary, BtConnectOptions, BtFuture,
        BtResult, SPP_UUID, format_bt_address, format_bt_device_key,
    },
    channel::{ByteChannel, ChannelError, ChannelFuture, ChannelResult},
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Scripted RFCOMM read behavior for [`MockBtDevice`].
#[derive(Debug, Clone)]
pub enum BtReadStep {
    Data(Vec<u8>),
    DelayData(Duration, Vec<u8>),
    Error(ChannelError),
}

/// Optional write fault injection for [`MockBtDevice`].
#[derive(Debug, Clone)]
pub enum BtWriteRule {
    FailAfter {
        remaining_bytes: usize,
        err: ChannelError,
    },
}

/// Simulated paired Bluetooth Classic printer with scripted reads, writes, and connect failures.
#[derive(Debug, Clone)]
pub struct MockBtDevice {
    pub summary: BtClassicDeviceSummary,
    pub connect_error: Option<ChannelError>,
    /// When set, `connect()` rejects attempts whose `insecure_rfcomm` differs with
    /// [`ChannelError::ConnectRefused`] (simulating models that enforce secure or insecure RFCOMM).
    pub required_insecure_rfcomm: Option<bool>,
    /// Unsolicited bytes available before the host writes its first request on a connection.
    pub stale_reads: VecDeque<BtReadStep>,
    /// Response bytes delivered after the host writes a command on the open connection.
    pub reads: VecDeque<BtReadStep>,
    pub write_rule: Option<BtWriteRule>,
    pub written: Vec<u8>,
    pub open_count: usize,
    pub total_connects: usize,
    pub last_connect_opts: Option<BtConnectOptions>,
    pub connect_attempts: Vec<BtConnectOptions>,
}

impl MockBtDevice {
    pub fn new(mac: [u8; 6], name: Option<&str>, paired: bool, has_spp: bool) -> Self {
        let uuids = if has_spp {
            vec![SPP_UUID.to_owned()]
        } else {
            vec!["0000110B-0000-1000-8000-00805F9B34FB".to_owned()]
        };
        Self {
            summary: BtClassicDeviceSummary {
                device_key: format_bt_device_key(mac),
                address: format_bt_address(mac),
                adapter_id: Some("default".to_owned()),
                name: name.map(str::to_owned),
                paired,
                connected: false,
                has_spp,
                uuids,
            },
            connect_error: None,
            required_insecure_rfcomm: None,
            stale_reads: VecDeque::new(),
            reads: VecDeque::new(),
            write_rule: None,
            written: Vec::new(),
            open_count: 0,
            total_connects: 0,
            last_connect_opts: None,
            connect_attempts: Vec::new(),
        }
    }

    pub fn brother_pt_p710bt(suffix: u8) -> Self {
        Self::new(
            [0x02, 0x00, 0x00, 0x71, 0x0B, suffix],
            Some(&format!("PT-P710BT_{suffix:04}")),
            true,
            true,
        )
    }

    pub fn brother_pt_p300bt(suffix: u8) -> Self {
        Self::new(
            [0x02, 0x00, 0x00, 0x30, 0x0B, suffix],
            Some(&format!("PT-P300BT_{suffix:04}")),
            true,
            true,
        )
    }

    pub fn brother_pt_p910bt(suffix: u8) -> Self {
        Self::new(
            [0x02, 0x00, 0x00, 0x91, 0x0B, suffix],
            Some(&format!("PT-P910BT_{suffix:04}")),
            true,
            true,
        )
    }

    pub fn epson_lw_c410(suffix: u8) -> Self {
        Self::new(
            [0x02, 0x00, 0x00, 0xC4, 0x10, suffix],
            Some(&format!("LW-C410@{suffix:02}")),
            true,
            true,
        )
    }

    pub fn epson_lw_600p(suffix: u8) -> Self {
        Self::new(
            [0x02, 0x00, 0x00, 0x06, 0x00, suffix],
            Some("LW-600P"),
            true,
            true,
        )
    }

    pub fn epson_lw_c610(suffix: u8) -> Self {
        Self::new(
            [0x02, 0x00, 0x00, 0xC6, 0x10, suffix],
            Some(&format!("LW-C610@{suffix:02}")),
            true,
            true,
        )
    }

    pub fn non_printer_headset(suffix: u8) -> Self {
        Self::new(
            [0x02, 0x00, 0x00, 0xAA, 0x00, suffix],
            Some("Office-Headset"),
            true,
            false,
        )
    }

    pub fn with_adapter_id(mut self, adapter_id: impl Into<String>) -> Self {
        self.summary.adapter_id = Some(adapter_id.into());
        self
    }

    pub fn push_read(&mut self, bytes: Vec<u8>) {
        self.reads.push_back(BtReadStep::Data(bytes));
    }

    pub fn push_read_step(&mut self, step: BtReadStep) {
        self.reads.push_back(step);
    }
}

#[derive(Default)]
struct MockBtStats {
    active_connections: usize,
    max_observed_concurrent_connections: usize,
    enumerate_calls: usize,
}

fn default_mock_adapters() -> Vec<BtAdapterInfo> {
    vec![BtAdapterInfo {
        adapter_id: "default".to_owned(),
        address: Some("02:00:00:00:00:00".to_owned()),
        powered: true,
    }]
}

/// Thread-safe mock [`BtClassicBackend`] supporting dynamic pair/unpair, scripted failures,
/// configurable adapters, and open-handle / concurrency tracking.
#[derive(Clone)]
pub struct MockBtClassicBackend {
    inner: Arc<Mutex<HashMap<String, MockBtDevice>>>,
    adapters: Arc<Mutex<Vec<BtAdapterInfo>>>,
    enumerate_error: Arc<Mutex<Option<ChannelError>>>,
    stats: Arc<Mutex<MockBtStats>>,
}

impl Default for MockBtClassicBackend {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            adapters: Arc::new(Mutex::new(default_mock_adapters())),
            enumerate_error: Arc::new(Mutex::new(None)),
            stats: Arc::new(Mutex::new(MockBtStats::default())),
        }
    }
}

impl MockBtClassicBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_adapters(&self, adapters: Vec<BtAdapterInfo>) {
        *self.adapters.lock().unwrap() = adapters;
    }

    pub fn active_connections(&self) -> usize {
        self.stats.lock().unwrap().active_connections
    }

    pub fn max_observed_concurrent_connections(&self) -> usize {
        self.stats
            .lock()
            .unwrap()
            .max_observed_concurrent_connections
    }

    pub fn reset_concurrency_stats(&self) {
        let mut stats = self.stats.lock().unwrap();
        stats.max_observed_concurrent_connections = stats.active_connections;
    }

    pub fn attach(&self, dev: MockBtDevice) -> String {
        let key = dev.summary.device_key.clone();
        self.inner.lock().unwrap().insert(key.clone(), dev);
        key
    }

    pub fn detach(&self, device_key: &str) {
        self.inner.lock().unwrap().remove(device_key);
    }

    pub fn set_enumerate_error(&self, err: Option<ChannelError>) {
        *self.enumerate_error.lock().unwrap() = err;
    }

    pub fn set_connect_error(&self, device_key: &str, err: Option<ChannelError>) {
        if let Some(dev) = self.inner.lock().unwrap().get_mut(device_key) {
            dev.connect_error = err;
        }
    }

    pub fn set_write_rule(&self, device_key: &str, rule: Option<BtWriteRule>) {
        if let Some(dev) = self.inner.lock().unwrap().get_mut(device_key) {
            dev.write_rule = rule;
        }
    }

    pub fn push_read(&self, device_key: &str, bytes: Vec<u8>) {
        if let Some(dev) = self.inner.lock().unwrap().get_mut(device_key) {
            dev.reads.push_back(BtReadStep::Data(bytes));
        }
    }

    pub fn push_read_step(&self, device_key: &str, step: BtReadStep) {
        if let Some(dev) = self.inner.lock().unwrap().get_mut(device_key) {
            dev.reads.push_back(step);
        }
    }

    pub fn written_bytes(&self, device_key: &str) -> Vec<u8> {
        self.inner
            .lock()
            .unwrap()
            .get(device_key)
            .map(|d| d.written.clone())
            .unwrap_or_default()
    }

    pub fn clear_written(&self, device_key: &str) {
        if let Some(dev) = self.inner.lock().unwrap().get_mut(device_key) {
            dev.written.clear();
        }
    }

    pub fn open_count(&self, device_key: &str) -> usize {
        self.inner
            .lock()
            .unwrap()
            .get(device_key)
            .map(|d| d.open_count)
            .unwrap_or(0)
    }

    pub fn total_connects(&self, device_key: &str) -> usize {
        self.inner
            .lock()
            .unwrap()
            .get(device_key)
            .map(|d| d.total_connects)
            .unwrap_or(0)
    }

    pub fn last_connect_opts(&self, device_key: &str) -> Option<BtConnectOptions> {
        self.inner
            .lock()
            .unwrap()
            .get(device_key)
            .and_then(|d| d.last_connect_opts)
    }

    pub fn connect_attempts(&self, device_key: &str) -> Vec<BtConnectOptions> {
        self.inner
            .lock()
            .unwrap()
            .get(device_key)
            .map(|d| d.connect_attempts.clone())
            .unwrap_or_default()
    }

    pub fn enumerate_calls(&self) -> usize {
        self.stats.lock().unwrap().enumerate_calls
    }
}

impl BtClassicBackend for MockBtClassicBackend {
    fn enumerate_adapters<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtAdapterInfo>>> {
        let adapters = self.adapters.clone();
        let enum_err = self.enumerate_error.clone();
        Box::pin(async move {
            if let Some(err) = enum_err.lock().unwrap().clone() {
                return Err(err);
            }
            let mut list = adapters.lock().unwrap().clone();
            list.sort_by(|a, b| a.adapter_id.cmp(&b.adapter_id));
            Ok(list)
        })
    }

    fn enumerate_paired<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtClassicDeviceSummary>>> {
        let inner = self.inner.clone();
        let enum_err = self.enumerate_error.clone();
        let stats = self.stats.clone();
        Box::pin(async move {
            stats.lock().unwrap().enumerate_calls += 1;
            if let Some(err) = enum_err.lock().unwrap().clone() {
                return Err(err);
            }
            let mut list: Vec<BtClassicDeviceSummary> = inner
                .lock()
                .unwrap()
                .values()
                .filter(|d| d.summary.paired)
                .map(|d| d.summary.clone())
                .collect();
            list.sort_by(|a, b| a.device_key.cmp(&b.device_key));
            Ok(list)
        })
    }

    fn connect<'a>(
        &'a self,
        device_key: &'a str,
        opts: BtConnectOptions,
    ) -> BtFuture<'a, BtResult<Box<dyn ByteChannel>>> {
        let inner = self.inner.clone();
        let stats = self.stats.clone();
        let key = device_key.to_owned();
        Box::pin(async move {
            let mut guard = inner.lock().unwrap();
            let dev = guard.get_mut(&key).ok_or(ChannelError::NotFound)?;
            dev.last_connect_opts = Some(opts);
            dev.connect_attempts.push(opts);
            dev.total_connects += 1;
            if let Some(err) = dev.connect_error.clone() {
                return Err(err);
            }
            if let Some(required) = dev.required_insecure_rfcomm
                && opts.insecure_rfcomm != required
            {
                return Err(ChannelError::ConnectRefused);
            }
            if dev.open_count > 0 {
                return Err(ChannelError::Busy);
            }
            dev.open_count += 1;
            {
                let mut st = stats.lock().unwrap();
                st.active_connections += 1;
                if st.active_connections > st.max_observed_concurrent_connections {
                    st.max_observed_concurrent_connections = st.active_connections;
                }
            }
            Ok(Box::new(MockBtChannel {
                inner: inner.clone(),
                stats,
                device_key: key,
                closed: false,
                has_written: false,
            }) as Box<dyn ByteChannel>)
        })
    }
}

struct MockBtChannel {
    inner: Arc<Mutex<HashMap<String, MockBtDevice>>>,
    stats: Arc<Mutex<MockBtStats>>,
    device_key: String,
    closed: bool,
    has_written: bool,
}

impl MockBtChannel {
    fn release(&mut self) {
        if !self.closed {
            self.closed = true;
            if let Some(dev) = self.inner.lock().unwrap().get_mut(&self.device_key) {
                dev.open_count = dev.open_count.saturating_sub(1);
            }
            let mut st = self.stats.lock().unwrap();
            st.active_connections = st.active_connections.saturating_sub(1);
        }
    }
}

impl Drop for MockBtChannel {
    fn drop(&mut self) {
        self.release();
    }
}

impl ByteChannel for MockBtChannel {
    fn read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<Vec<u8>>> {
        let inner = self.inner.clone();
        let key = self.device_key.clone();
        let closed = self.closed;
        let has_written = self.has_written;
        Box::pin(async move {
            if closed {
                return Err(ChannelError::Detached);
            }
            let (step, from_stale) = {
                let mut guard = inner.lock().unwrap();
                let dev = guard.get_mut(&key).ok_or(ChannelError::Detached)?;
                let (raw_step, from_stale) = if !has_written {
                    (dev.stale_reads.pop_front(), true)
                } else if let Some(stale) = dev.stale_reads.pop_front() {
                    (Some(stale), true)
                } else {
                    (dev.reads.pop_front(), false)
                };
                let step = match raw_step {
                    Some(BtReadStep::Data(mut bytes)) => {
                        if bytes.len() > max_len {
                            let tail = bytes.split_off(max_len);
                            let queue = if from_stale {
                                &mut dev.stale_reads
                            } else {
                                &mut dev.reads
                            };
                            queue.push_front(BtReadStep::Data(tail));
                        }
                        Some(BtReadStep::Data(bytes))
                    }
                    other => other,
                };
                (step, from_stale)
            };
            match step {
                Some(BtReadStep::Data(bytes)) => Ok(bytes),
                Some(BtReadStep::DelayData(delay, bytes)) => {
                    if delay > timeout {
                        tokio::time::sleep(timeout).await;
                        return Err(ChannelError::Timeout);
                    }
                    tokio::time::sleep(delay).await;
                    if bytes.len() > max_len {
                        let mut head = bytes;
                        let tail = head.split_off(max_len);
                        if let Some(dev) = inner.lock().unwrap().get_mut(&key) {
                            let queue = if from_stale {
                                &mut dev.stale_reads
                            } else {
                                &mut dev.reads
                            };
                            queue.push_front(BtReadStep::Data(tail));
                        }
                        Ok(head)
                    } else {
                        Ok(bytes)
                    }
                }
                Some(BtReadStep::Error(err)) => Err(err),
                None => Err(ChannelError::Timeout),
            }
        })
    }

    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        _timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>> {
        let inner = self.inner.clone();
        let key = self.device_key.clone();
        let closed = self.closed;
        let payload = data.to_vec();
        Box::pin(async move {
            if closed {
                return Err(ChannelError::Detached);
            }
            let mut guard = inner.lock().unwrap();
            let dev = guard.get_mut(&key).ok_or(ChannelError::Detached)?;
            if let Some(BtWriteRule::FailAfter {
                remaining_bytes,
                err,
            }) = &mut dev.write_rule
            {
                if *remaining_bytes == 0 {
                    return Err(err.clone());
                }
                let allowed = payload.len().min(*remaining_bytes);
                *remaining_bytes -= allowed;
                if allowed > 0 {
                    dev.written.extend_from_slice(&payload[..allowed]);
                    self.has_written = true;
                }
                if allowed < payload.len() {
                    return Err(err.clone());
                }
                return Ok(allowed);
            }
            if !payload.is_empty() {
                dev.written.extend_from_slice(&payload);
                self.has_written = true;
            }
            Ok(payload.len())
        })
    }

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>> {
        Box::pin(async move {
            self.release();
            Ok(())
        })
    }
}

/// Builds a valid fixed 64-byte Epson Gen1 Bluetooth Classic ASCII `@BDC ST` status frame.
pub fn epson_ascii_bdc_st_frame(st: u8, er: u8, tw: u8, tr: u8) -> Vec<u8> {
    let mut frame = vec![b' '; 64];
    let text = format!("@BDC ST\r\nST:{st:02X};ER:{er:02X};TW:{tw:02X};TR:{tr:02X};EI:00;\r\n");
    let bytes = text.as_bytes();
    frame[..bytes.len()].copy_from_slice(bytes);
    frame[63] = 0xFF;
    frame
}

/// Builds a valid Epson Gen2 Bluetooth Classic `@BDC ST2\r\n` frame wrapping a 78-byte binary
/// status block (`92` bytes when `include_trailer` is true, `91` bytes when false).
pub fn epson_bdc_st2_78b_frame(
    st: u8,
    er: u8,
    tw: u8,
    tr: u8,
    pp: u16,
    include_trailer: bool,
) -> Vec<u8> {
    let mut payload = [0u8; 78];
    payload[0] = 78;
    payload[1] = st;
    payload[2] = er;
    payload[3] = tw;
    payload[4] = tr;
    let pp_be = pp.to_be_bytes();
    payload[12] = pp_be[0];
    payload[13] = pp_be[1];

    let declared: u16 = if include_trailer { 80 } else { 79 };
    let mut frame = Vec::with_capacity(12 + usize::from(declared));
    frame.extend_from_slice(b"@BDC ST2\r\n");
    frame.extend_from_slice(&declared.to_le_bytes());
    frame.push(0x00); // 1-byte lead
    frame.extend_from_slice(&payload);
    if include_trailer {
        frame.push(0x0C); // 1-byte trailer
    }
    frame
}
