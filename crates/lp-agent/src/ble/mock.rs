//! Scriptable in-memory mock BLE GATT backend for deterministic unit and integration tests.
//!
//! Simulates both Brother standard BLE GATT (`A76EB9E0`: `E1`/`E2`/`E3`/`E4`, MTU 512/23,
//! `forcePairing`, `06 F0 <mtuCount> 00` WOR burst + `06 F0 01`/`02` ACK, `E1` `0x80` NO_DATA
//! retry) and Epson Dialog SPS (`...5cb7`: TX/RX/Flow Control `0x02`/`0x01`, MTU 247/23, 36-byte
//! `@BDC ST2` 22-byte binary status frames) without touching real Bluetooth hardware.

#[path = "mock_conn.rs"]
mod conn;

use conn::MockBleConnection;

use crate::ble::{
    BleBackend, BleCharProps, BleCharacteristicInfo, BleDeviceSummary, BleError, BleFuture,
    BleGattConnection, BleGattNotification, DEFAULT_BLE_MTU,
    brother_gatt::{BROTHER_WOR_ACK_OK, BROTHER_WOR_MAGIC},
    epson_dsps::DSPS_FLOW_OFF,
    format_bt_address_u64, normalize_uuid, uuid_eq,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};

pub const BROTHER_BLE_SERVICE: &str = "a76eb9e0-f3ac-4990-84cf-3a94d2426b2b";
pub const BROTHER_BLE_E1_READ: &str = "a76eb9e1-f3ac-4990-84cf-3a94d2426b2b";
pub const BROTHER_BLE_E2_WRITE: &str = "a76eb9e2-f3ac-4990-84cf-3a94d2426b2b";
pub const BROTHER_BLE_E3_WOR: &str = "a76eb9e3-f3ac-4990-84cf-3a94d2426b2b";
pub const BROTHER_BLE_E4_NOTIFY: &str = "a76eb9e4-f3ac-4990-84cf-3a94d2426b2b";

pub const EPSON_DSPS_SERVICE: &str = "0783b03e-8535-b5a0-7140-a304d2495cb7";
pub const EPSON_DSPS_TX: &str = "0783b03e-8535-b5a0-7140-a304d2495cba";
pub const EPSON_DSPS_RX: &str = "0783b03e-8535-b5a0-7140-a304d2495cb8";
pub const EPSON_DSPS_FLOW: &str = "0783b03e-8535-b5a0-7140-a304d2495cb9";

/// Recorded GATT operation trace item for verifying handshake order and exact parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockBleEvent {
    Connect,
    RequestMtu(u16),
    Discover(String),
    EnableNotify(String),
    DisableNotify(String),
    Write {
        char_uuid: String,
        with_response: bool,
        len: usize,
        bytes: Vec<u8>,
    },
    Read(String),
    Disconnect,
}

/// Vendor behavior mode inside [`MockBleDevice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockBleProtocol {
    BrotherGatt,
    EpsonDsps,
}

/// Scriptable mock BLE peripheral.
#[derive(Debug, Clone)]
pub struct MockBleDevice {
    pub summary: BleDeviceSummary,
    pub protocol: MockBleProtocol,
    /// When `false`, device is returned only by `scan_once`, not `enumerate_paired`.
    pub visible_in_scan: bool,
    /// Negotiated MTU returned by `request_mtu` (clamped to `desired`, min 23).
    pub max_mtu: u16,
    /// When `true`, `request_mtu` fails so caller must fall back to 23.
    pub fail_mtu_request: bool,
    /// Number of initial transient connect failures before succeeding.
    pub connect_failures_remaining: u32,
    /// Permanent connect error if set.
    pub connect_error: Option<BleError>,
    /// Error injected after `write_fail_after_bytes` payload bytes have been written.
    pub write_fail_after_bytes: Option<usize>,
    pub write_fail_error: Option<BleError>,
    /// Brother: expose E3 WOR+ACK characteristic.
    pub brother_has_e3: bool,
    /// Brother: expose E4 Read Notify characteristic.
    pub brother_has_e4: bool,
    /// Brother: custom ACK reply byte on E3 (`0x01` ok, `0x02` err, `None` = drop ACK to test timeout).
    pub brother_e3_ack_code: Option<u8>,
    /// Brother E1 fallback: return GATT `0x80` (`NO_DATA`) this many times before returning next read chunk.
    pub brother_e1_no_data_count: usize,
    /// Epson DSPS: emit XOFF (`0x02`) after this many TX chunks, then XON (`0x01`) on next recv.
    pub epson_xoff_after_chunks: Option<usize>,
    /// Whether TX advertises `write_without_response` (true in standard DSPS).
    pub epson_tx_wor: bool,

    /// Queued logical replies pushed to `E4` Notify / `E1` Read (Brother) or `RX` Notify (Epson).
    pub scripted_replies: VecDeque<Vec<u8>>,
    /// Persistent fallback reply when `scripted_replies` is empty on a status query.
    pub fallback_reply: Option<Vec<u8>>,
    /// Reassembled logical payload bytes received from the host (unwrapped from Brother E3 framing).
    pub logical_written: Vec<u8>,
    /// Complete GATT trace in chronological order.
    pub events: Vec<MockBleEvent>,

    // Internal simulation state per device.
    e3_burst_expected_packets: usize,
    e3_burst_seen_packets: usize,
    e3_burst_buf: Vec<u8>,
    epson_tx_chunks_seen: usize,
    epson_xoff_pending_xon: bool,
    pending_notifications: VecDeque<BleGattNotification>,
}

impl MockBleDevice {
    fn synthetic_mac(index: u8) -> (String, String) {
        let addr_u64 = 0x0200_0000_0100u64 + u64::from(index);
        let addr = format_bt_address_u64(addr_u64);
        let key = format!("{addr_u64:012X}");
        (key, addr)
    }

    fn base(
        index: u8,
        name: Option<&str>,
        paired: bool,
        service_uuids: Vec<String>,
        protocol: MockBleProtocol,
        max_mtu: u16,
    ) -> Self {
        let (device_key, address) = Self::synthetic_mac(index);
        Self {
            summary: BleDeviceSummary {
                device_key,
                address: Some(address),
                name: name.map(str::to_owned),
                paired,
                connected: false,
                service_uuids,
                rssi: Some(-54),
            },
            protocol,
            visible_in_scan: true,
            max_mtu,
            fail_mtu_request: false,
            connect_failures_remaining: 0,
            connect_error: None,
            write_fail_after_bytes: None,
            write_fail_error: None,
            brother_has_e3: protocol == MockBleProtocol::BrotherGatt,
            brother_has_e4: protocol == MockBleProtocol::BrotherGatt,
            brother_e3_ack_code: (protocol == MockBleProtocol::BrotherGatt)
                .then_some(BROTHER_WOR_ACK_OK),
            brother_e1_no_data_count: 0,
            epson_xoff_after_chunks: None,
            epson_tx_wor: true,
            scripted_replies: VecDeque::new(),
            fallback_reply: None,
            logical_written: Vec::new(),
            events: Vec::new(),
            e3_burst_expected_packets: 0,
            e3_burst_seen_packets: 0,
            e3_burst_buf: Vec::new(),
            epson_tx_chunks_seen: 0,
            epson_xoff_pending_xon: false,
            pending_notifications: VecDeque::new(),
        }
    }

    pub fn brother_pt_p320bt(index: u8) -> Self {
        Self::brother_ble(index, "PT-P320BT1234", true)
    }

    pub fn brother_pt_n25bt(index: u8) -> Self {
        Self::brother_ble(index, "PT-N25BT_5678", true)
    }

    pub fn brother_ble(index: u8, name: &str, paired: bool) -> Self {
        Self::base(
            index,
            Some(name),
            paired,
            vec![BROTHER_BLE_SERVICE.to_owned()],
            MockBleProtocol::BrotherGatt,
            512,
        )
    }

    pub fn epson_ble(index: u8, model_name: &str, paired: bool) -> Self {
        let name = format!("{model_name}@000{index:02X}");
        Self::base(
            index,
            Some(&name),
            paired,
            vec![EPSON_DSPS_SERVICE.to_owned()],
            MockBleProtocol::EpsonDsps,
            247,
        )
    }

    pub fn non_printer(index: u8, name: &str, paired: bool) -> Self {
        Self::base(
            index,
            Some(name),
            paired,
            vec!["0000180f-0000-1000-8000-00805f9b34fb".to_owned()],
            MockBleProtocol::BrotherGatt,
            23,
        )
    }

    pub fn epson_lw_c630(index: u8) -> Self {
        Self::epson_ble(index, "LW-C630", true)
    }

    pub fn epson_lw_z730(index: u8) -> Self {
        Self::epson_ble(index, "LW-Z730", true)
    }

    pub fn epson_lw_c650(index: u8) -> Self {
        Self::epson_ble(index, "LW-C650", true)
    }

    pub fn push_reply(&mut self, bytes: Vec<u8>) {
        self.scripted_replies.push_back(bytes);
    }

    fn characteristics_for_service(
        &self,
        service_uuid: &str,
    ) -> Result<Vec<BleCharacteristicInfo>, BleError> {
        let info = |uuid: &str, properties| BleCharacteristicInfo {
            uuid: uuid.to_owned(),
            properties,
        };
        match self.protocol {
            MockBleProtocol::BrotherGatt if uuid_eq(service_uuid, BROTHER_BLE_SERVICE) => {
                let mut out = vec![
                    info(
                        BROTHER_BLE_E1_READ,
                        BleCharProps {
                            read: true,
                            ..Default::default()
                        },
                    ),
                    info(
                        BROTHER_BLE_E2_WRITE,
                        BleCharProps {
                            write: true,
                            ..Default::default()
                        },
                    ),
                ];
                if self.brother_has_e3 {
                    out.push(info(
                        BROTHER_BLE_E3_WOR,
                        BleCharProps {
                            write_without_response: true,
                            notify: true,
                            ..Default::default()
                        },
                    ));
                }
                if self.brother_has_e4 {
                    out.push(info(
                        BROTHER_BLE_E4_NOTIFY,
                        BleCharProps {
                            notify: true,
                            ..Default::default()
                        },
                    ));
                }
                Ok(out)
            }
            MockBleProtocol::EpsonDsps if uuid_eq(service_uuid, EPSON_DSPS_SERVICE) => Ok(vec![
                info(
                    EPSON_DSPS_TX,
                    BleCharProps {
                        write: !self.epson_tx_wor,
                        write_without_response: self.epson_tx_wor,
                        ..Default::default()
                    },
                ),
                info(
                    EPSON_DSPS_RX,
                    BleCharProps {
                        notify: true,
                        ..Default::default()
                    },
                ),
                info(
                    EPSON_DSPS_FLOW,
                    BleCharProps {
                        notify: true,
                        ..Default::default()
                    },
                ),
            ]),
            _ => Err(BleError::NotFound),
        }
    }

    fn queue_next_logical_reply(&mut self, char_uuid: &str) {
        let reply = self
            .scripted_replies
            .pop_front()
            .or_else(|| self.fallback_reply.clone());
        if let Some(bytes) = reply {
            self.pending_notifications.push_back(BleGattNotification {
                characteristic_uuid: char_uuid.to_owned(),
                data: bytes,
            });
        }
    }

    fn handle_write(
        &mut self,
        char_uuid: &str,
        data: &[u8],
        with_response: bool,
    ) -> Result<(), BleError> {
        let ch = normalize_uuid(char_uuid);
        self.events.push(MockBleEvent::Write {
            char_uuid: ch.clone(),
            with_response,
            len: data.len(),
            bytes: data.to_vec(),
        });

        if let Some(limit) = self.write_fail_after_bytes
            && self.logical_written.len() >= limit
        {
            return Err(self.write_fail_error.clone().unwrap_or(BleError::Detached));
        }

        match self.protocol {
            MockBleProtocol::BrotherGatt => {
                if uuid_eq(&ch, BROTHER_BLE_E2_WRITE) {
                    // Single 0x00 byte when E3 is enabled is the forcePairing write (not printer data).
                    if self.brother_has_e3 && data == [0x00] {
                        return Ok(());
                    }
                    self.logical_written.extend_from_slice(data);
                    self.maybe_trigger_brother_reply(data);
                } else if uuid_eq(&ch, BROTHER_BLE_E3_WOR) {
                    if self.e3_burst_expected_packets == 0 {
                        if data.len() < 4 || data[0..2] != BROTHER_WOR_MAGIC {
                            return Err(BleError::Io("无效的 Brother E3 突发帧头".into()));
                        }
                        self.e3_burst_expected_packets = usize::from(data[2]).max(1);
                        self.e3_burst_seen_packets = 1;
                        self.e3_burst_buf.clear();
                        self.e3_burst_buf.extend_from_slice(&data[4..]);
                    } else {
                        self.e3_burst_seen_packets += 1;
                        self.e3_burst_buf.extend_from_slice(data);
                    }
                    if self.e3_burst_seen_packets >= self.e3_burst_expected_packets {
                        let completed = std::mem::take(&mut self.e3_burst_buf);
                        self.e3_burst_expected_packets = 0;
                        self.e3_burst_seen_packets = 0;
                        self.logical_written.extend_from_slice(&completed);
                        if let Some(code) = self.brother_e3_ack_code {
                            self.pending_notifications.push_back(BleGattNotification {
                                characteristic_uuid: BROTHER_BLE_E3_WOR.to_owned(),
                                data: vec![BROTHER_WOR_MAGIC[0], BROTHER_WOR_MAGIC[1], code],
                            });
                        }
                        if self.brother_e3_ack_code == Some(BROTHER_WOR_ACK_OK) {
                            self.maybe_trigger_brother_reply(&completed);
                        }
                    }
                }
            }
            MockBleProtocol::EpsonDsps => {
                if uuid_eq(&ch, EPSON_DSPS_TX) {
                    self.logical_written.extend_from_slice(data);
                    self.epson_tx_chunks_seen += 1;
                    if self.epson_xoff_after_chunks == Some(self.epson_tx_chunks_seen) {
                        self.pending_notifications.push_back(BleGattNotification {
                            characteristic_uuid: EPSON_DSPS_FLOW.to_owned(),
                            data: vec![DSPS_FLOW_OFF],
                        });
                        self.epson_xoff_pending_xon = true;
                    }
                    // Queue status response when in-band `I 00 00` or `I 05 00` arrives, or
                    // flush scripted replies when job end `@` frame finishes.
                    if data
                        .windows(8)
                        .any(|w| w == [0x1B, 0x7B, 0x05, 0x49, 0x00, 0x00, 0x49, 0x7D])
                    {
                        self.queue_next_logical_reply(EPSON_DSPS_RX);
                    } else if data
                        .windows(6)
                        .any(|w| w == [0x1B, 0x7B, 0x03, 0x40, 0x40, 0x7D])
                    {
                        while let Some(reply) = self.scripted_replies.pop_front() {
                            self.pending_notifications.push_back(BleGattNotification {
                                characteristic_uuid: EPSON_DSPS_RX.to_owned(),
                                data: reply,
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn maybe_trigger_brother_reply(&mut self, logical_chunk: &[u8]) {
        if !self.brother_has_e4 {
            return;
        }
        if logical_chunk == [0x1B, 0x69, 0x53] {
            self.queue_next_logical_reply(BROTHER_BLE_E4_NOTIFY);
        } else if logical_chunk.ends_with(&[0x1A]) || logical_chunk.ends_with(&[0x0C]) {
            // Drain up to 3 scripted notifications (Printing -> Completed -> Waiting) per page.
            for _ in 0..3 {
                if let Some(reply) = self.scripted_replies.pop_front() {
                    self.pending_notifications.push_back(BleGattNotification {
                        characteristic_uuid: BROTHER_BLE_E4_NOTIFY.to_owned(),
                        data: reply,
                    });
                }
            }
        }
    }
}

struct MockBleState {
    devices: BTreeMap<String, MockBleDevice>,
    adapter_enabled: bool,
    max_concurrent: usize,
    active_connections: usize,
    scan_count: usize,
    enumerate_error: Option<BleError>,
    scan_error: Option<BleError>,
}

/// Thread-safe mock BLE backend injectable into [`crate::session::DeviceManager`].
#[derive(Clone)]
pub struct MockBleBackend {
    state: Arc<Mutex<MockBleState>>,
}

impl Default for MockBleBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MockBleBackend {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(MockBleState {
                devices: BTreeMap::new(),
                adapter_enabled: true,
                max_concurrent: 3,
                active_connections: 0,
                scan_count: 0,
                enumerate_error: None,
                scan_error: None,
            })),
        }
    }

    pub fn set_max_concurrent(&self, max: usize) {
        self.state.lock().unwrap().max_concurrent = max;
    }

    pub fn scan_count(&self) -> usize {
        self.state.lock().unwrap().scan_count
    }

    pub fn active_connections(&self) -> usize {
        self.state.lock().unwrap().active_connections
    }

    pub fn attach(&self, dev: MockBleDevice) -> String {
        let key = dev.summary.device_key.clone();
        self.state.lock().unwrap().devices.insert(key.clone(), dev);
        key
    }

    pub fn detach(&self, device_key: &str) {
        self.state.lock().unwrap().devices.remove(device_key);
    }

    pub fn with_device<F, R>(&self, device_key: &str, f: F) -> Option<R>
    where
        F: FnOnce(&mut MockBleDevice) -> R,
    {
        self.state
            .lock()
            .unwrap()
            .devices
            .get_mut(device_key)
            .map(f)
    }

    pub fn logical_written(&self, device_key: &str) -> Vec<u8> {
        self.state
            .lock()
            .unwrap()
            .devices
            .get(device_key)
            .map(|d| d.logical_written.clone())
            .unwrap_or_default()
    }

    pub fn events(&self, device_key: &str) -> Vec<MockBleEvent> {
        self.state
            .lock()
            .unwrap()
            .devices
            .get(device_key)
            .map(|d| d.events.clone())
            .unwrap_or_default()
    }

    pub fn set_enumerate_error(&self, err: Option<BleError>) {
        self.state.lock().unwrap().enumerate_error = err;
    }

    pub fn set_adapter_enabled(&self, enabled: bool) {
        self.state.lock().unwrap().adapter_enabled = enabled;
    }

    pub fn set_scan_error(&self, err: Option<BleError>) {
        self.state.lock().unwrap().scan_error = err;
    }
}

impl BleBackend for MockBleBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn has_enabled_adapter(&self) -> BleFuture<'_, bool> {
        let enabled = self.state.lock().unwrap().adapter_enabled;
        Box::pin(async move { Ok(enabled) })
    }

    fn max_concurrent_connections(&self) -> usize {
        self.state.lock().unwrap().max_concurrent
    }

    fn enumerate_paired(&self) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        Box::pin(async {
            let guard = self.state.lock().unwrap();
            if let Some(ref err) = guard.enumerate_error {
                return Err(err.clone());
            }
            Ok(guard
                .devices
                .values()
                .filter(|d| d.summary.paired)
                .map(|d| d.summary.clone())
                .collect())
        })
    }

    fn scan_once(
        &self,
        service_uuids: &[String],
        _duration: Duration,
    ) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        let wanted: Vec<String> = service_uuids.iter().map(|u| normalize_uuid(u)).collect();
        Box::pin(async move {
            let mut guard = self.state.lock().unwrap();
            guard.scan_count += 1;
            if let Some(ref err) = guard.scan_error {
                return Err(err.clone());
            }
            Ok(guard
                .devices
                .values()
                .filter(|d| {
                    d.visible_in_scan
                        && (wanted.is_empty()
                            || d.summary
                                .service_uuids
                                .iter()
                                .any(|u| wanted.iter().any(|w| uuid_eq(u, w))))
                })
                .map(|d| d.summary.clone())
                .collect())
        })
    }

    fn connect_gatt(
        &self,
        device_key: &str,
        _timeout: Duration,
    ) -> BleFuture<'_, Box<dyn BleGattConnection>> {
        let key = device_key.to_owned();
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            if guard.active_connections >= guard.max_concurrent {
                return Err(BleError::Busy);
            }
            let dev = guard.devices.get_mut(&key).ok_or(BleError::NotFound)?;
            dev.events.push(MockBleEvent::Connect);
            if let Some(ref err) = dev.connect_error {
                return Err(err.clone());
            }
            if dev.connect_failures_remaining > 0 {
                dev.connect_failures_remaining -= 1;
                return Err(BleError::Timeout);
            }
            dev.summary.connected = true;
            dev.e3_burst_expected_packets = 0;
            dev.e3_burst_seen_packets = 0;
            dev.e3_burst_buf.clear();
            dev.epson_tx_chunks_seen = 0;
            dev.epson_xoff_pending_xon = false;
            guard.active_connections += 1;
            Ok(Box::new(MockBleConnection {
                state: Arc::clone(&state),
                device_key: key,
                mtu: DEFAULT_BLE_MTU,
                disconnected: false,
            }) as Box<dyn BleGattConnection>)
        })
    }
}

/// Builds a valid 36-byte Epson `@BDC ST2\r\n` BLE status frame wrapping a 22-byte binary status
/// block (`LW-C630` / `LW-Z730` / `LW-C650`).
pub fn epson_ble_bdc_st2_36b(
    status: u8,
    error: u8,
    error_remain: u8,
    width_code: u8,
    media_type: u8,
    completed_pages: u16,
) -> Vec<u8> {
    let mut payload = [0u8; 22];
    payload[0] = 22;
    payload[1] = status;
    payload[2] = error;
    payload[3] = error_remain;
    payload[6] = width_code;
    payload[7] = media_type;
    let pp = completed_pages.to_be_bytes();
    payload[12] = pp[0];
    payload[13] = pp[1];
    let mut frame = Vec::with_capacity(36);
    frame.extend_from_slice(b"@BDC ST2\r\n");
    frame.extend_from_slice(&24u16.to_le_bytes());
    frame.push(0x00);
    frame.extend_from_slice(&payload);
    frame.push(0x00);
    frame
}
