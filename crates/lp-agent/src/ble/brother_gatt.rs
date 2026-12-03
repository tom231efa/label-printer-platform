//! Brother standard BLE GATT transport framing implementing [`ByteChannel`].
//!
//! Strictly follows official software behavior:
//! - Connect with up to 3 attempts and `max(5000 ms, configured)` timeout.
//! - Request ATT MTU 512 (fallback to 23).
//! - Discover the `A76EB9E0` service and its 4 characteristics (`E1` Read fallback,
//!   `E2` Write-With-Response + pairing trigger, `E3` Write-Without-Response + ACK Notify,
//!   `E4` Read Notify).
//! - Enable CCCD notifications on `E3` and `E4` (5 s timeout each).
//! - If `E3` is present, write `[0x00]` with response to `E2` (60 s timeout) to trigger OS
//!   pairing/link encryption before sending any Write-Without-Response frames.
//! - Preferred `E3` WOR burst framing: `mtu_data_size = mtu - 5` (minimum 18), up to 8 MTU
//!   packets per burst (`max_burst_payload = mtu_data_size * 8 - 4`), 4-byte burst header
//!   `06 F0 <mtu_count> 00`, waiting for 3-byte `E3` ACK (`06 F0 01` ok / `06 F0 02` error) with
//!   3 s timeout for `<= 1024 B` writes and 10 s timeout for `> 1024 B` writes.
//! - Fallbacks when `E3`/`E4` are absent: `E2` Write-With-Response and `E1` polling Read
//!   (retrying when the peripheral reports ATT status `0x80` = no data ready).

use crate::{
    ble::{BleBackend, BleError, BleGattConnection, DEFAULT_BLE_MTU, STANDARD_CCCD_UUID, uuid_eq},
    channel::{ByteChannel, ChannelError, ChannelFuture, ChannelResult},
};
use lp_agent_proto::CatalogBleRule;
use std::{collections::VecDeque, time::Duration};
use tokio::time::Instant;

/// Standard Brother BLE GATT header magic for WOR burst framing and ACK notifications.
pub const BROTHER_WOR_MAGIC: [u8; 2] = [0x06, 0xF0];
/// Brother `E3` ACK byte meaning the burst succeeded.
pub const BROTHER_WOR_ACK_OK: u8 = 0x01;
/// Brother `E3` ACK byte meaning the burst failed.
pub const BROTHER_WOR_ACK_ERR: u8 = 0x02;
/// Brother `E1` Read ATT status code indicating no response bytes are ready yet.
pub const BROTHER_E1_NO_DATA_STATUS: u8 = 0x80;
/// Maximum bytes queued from `E4` notifications (matching official 512-byte RX buffer).
pub const BROTHER_E4_RX_QUEUE_CAPACITY: usize = 512;

const BROTHER_WOR_HEADER_OVERHEAD: usize = 5;
const BROTHER_WOR_MAX_PACKETS_PER_BURST: usize = 8;
const BROTHER_WOR_PREFIX_LEN: usize = 4;
const BROTHER_SMALL_WRITE_THRESHOLD: usize = 1024;

/// Table-driven Brother BLE GATT configuration constructed from a [`CatalogBleRule`].
#[derive(Debug, Clone)]
pub struct BrotherBleGattConfig {
    pub service_uuid: String,
    pub e1_read_uuid: String,
    pub e2_write_uuid: String,
    pub e3_wor_ack_uuid: Option<String>,
    pub e4_notify_uuid: Option<String>,
    pub cccd_uuid: Option<String>,
    pub mtu_request: u16,
    pub connect_retries: u32,
    pub connect_timeout: Duration,
    pub connect_retry_delay: Duration,
    pub cccd_timeout: Duration,
    pub force_pairing_timeout: Duration,
    pub small_ack_timeout: Duration,
    pub large_ack_timeout: Duration,
    pub e1_poll_interval: Duration,
}

impl BrotherBleGattConfig {
    pub fn from_rule(rule: &CatalogBleRule) -> Self {
        Self {
            service_uuid: rule.service_uuid.clone(),
            e1_read_uuid: rule.rx_uuid.clone(),
            e2_write_uuid: rule.tx_uuid.clone(),
            e3_wor_ack_uuid: rule.write_notify_uuid.clone(),
            e4_notify_uuid: rule.notify_uuid.clone(),
            cccd_uuid: rule
                .cccd_uuid
                .clone()
                .or_else(|| Some(STANDARD_CCCD_UUID.to_owned())),
            mtu_request: rule.mtu_request.unwrap_or(512),
            connect_retries: 3,
            connect_timeout: Duration::from_secs(5),
            connect_retry_delay: Duration::from_millis(250),
            cccd_timeout: Duration::from_secs(5),
            force_pairing_timeout: Duration::from_secs(60),
            small_ack_timeout: Duration::from_secs(3),
            large_ack_timeout: Duration::from_secs(10),
            e1_poll_interval: Duration::from_millis(25),
        }
    }

    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout.max(Duration::from_secs(5));
        self
    }

    pub fn fast_for_tests(mut self) -> Self {
        self.connect_timeout = Duration::from_secs(1);
        self.connect_retry_delay = Duration::from_millis(5);
        self.cccd_timeout = Duration::from_secs(1);
        self.force_pairing_timeout = Duration::from_secs(1);
        self.small_ack_timeout = Duration::from_millis(250);
        self.large_ack_timeout = Duration::from_millis(500);
        self.e1_poll_interval = Duration::from_millis(5);
        self
    }
}

/// Computes `(mtu_data_size, max_burst_payload)` for Brother `E3` WOR framing.
pub fn brother_wor_burst_geometry(mtu: u16) -> (usize, usize) {
    let mtu_data_size = usize::from(mtu)
        .saturating_sub(BROTHER_WOR_HEADER_OVERHEAD)
        .max(usize::from(DEFAULT_BLE_MTU) - BROTHER_WOR_HEADER_OVERHEAD);
    let max_burst_payload =
        (mtu_data_size * BROTHER_WOR_MAX_PACKETS_PER_BURST).saturating_sub(BROTHER_WOR_PREFIX_LEN);
    (mtu_data_size, max_burst_payload)
}

/// Builds the Brother `E3` WOR burst frame (`06 F0 <mtu_count> 00` + `payload`) and returns the
/// framed bytes together with `mtu_count` (1..=8).
pub fn build_brother_wor_burst(payload: &[u8], mtu_data_size: usize) -> (Vec<u8>, u8) {
    let total_len = payload.len() + BROTHER_WOR_PREFIX_LEN;
    let mtu_count = total_len.div_ceil(mtu_data_size).clamp(1, 255) as u8;
    let mut frame = Vec::with_capacity(total_len);
    frame.extend_from_slice(&[BROTHER_WOR_MAGIC[0], BROTHER_WOR_MAGIC[1], mtu_count, 0x00]);
    frame.extend_from_slice(payload);
    (frame, mtu_count)
}

/// Active Brother BLE GATT [`ByteChannel`] session.
pub struct BrotherBleChannel {
    conn: Box<dyn BleGattConnection>,
    cfg: BrotherBleGattConfig,
    mtu: u16,
    has_e1: bool,
    has_e2: bool,
    has_e3: bool,
    has_e4: bool,
    rx_queue: VecDeque<u8>,
}

impl BrotherBleChannel {
    /// Connects to `device_key`, executes the Brother BLE GATT initialization sequence, and
    /// returns a ready-to-use bidirectional [`ByteChannel`].
    pub async fn open(
        backend: &dyn BleBackend,
        device_key: &str,
        cfg: BrotherBleGattConfig,
    ) -> Result<Self, BleError> {
        let mut conn = connect_with_retries(backend, device_key, &cfg).await?;

        // 1. Negotiate MTU (512 preferred, fallback 23).
        let mtu = match conn.request_mtu(cfg.mtu_request, cfg.connect_timeout).await {
            Ok(negotiated) if negotiated >= DEFAULT_BLE_MTU => negotiated,
            _ => DEFAULT_BLE_MTU,
        };

        // 2. Discover Brother GATT service characteristics.
        let chars = match conn
            .discover_characteristics(&cfg.service_uuid, cfg.cccd_timeout)
            .await
        {
            Ok(list) => list,
            Err(err) => {
                let _ = conn.disconnect().await;
                return Err(err);
            }
        };

        let has_e1 = chars.iter().any(|c| uuid_eq(&c.uuid, &cfg.e1_read_uuid));
        let has_e2 = chars.iter().any(|c| uuid_eq(&c.uuid, &cfg.e2_write_uuid));
        let has_e3 = cfg
            .e3_wor_ack_uuid
            .as_deref()
            .is_some_and(|u| chars.iter().any(|c| uuid_eq(&c.uuid, u)));
        let has_e4 = cfg
            .e4_notify_uuid
            .as_deref()
            .is_some_and(|u| chars.iter().any(|c| uuid_eq(&c.uuid, u)));

        if (!has_e3 && !has_e2) || (!has_e4 && !has_e1) {
            let _ = conn.disconnect().await;
            return Err(BleError::Io("未发现完整的 Brother BLE 打印特征".into()));
        }

        // 3. Enable CCCD notifications on E3 (ACK) and E4 (RX) with 5s timeout each.
        if has_e3
            && let Some(e3_uuid) = cfg.e3_wor_ack_uuid.as_deref()
            && let Err(err) = conn
                .enable_notify(
                    &cfg.service_uuid,
                    e3_uuid,
                    cfg.cccd_uuid.as_deref(),
                    cfg.cccd_timeout,
                )
                .await
        {
            let _ = conn.disconnect().await;
            return Err(err);
        }
        if has_e4
            && let Some(e4_uuid) = cfg.e4_notify_uuid.as_deref()
            && let Err(err) = conn
                .enable_notify(
                    &cfg.service_uuid,
                    e4_uuid,
                    cfg.cccd_uuid.as_deref(),
                    cfg.cccd_timeout,
                )
                .await
        {
            let _ = conn.disconnect().await;
            return Err(err);
        }

        // 4. When E3 WOR is active, trigger OS bonding/encryption via a 1-byte `0x00`
        //    Write-With-Response on E2 (60s timeout) before any WOR write.
        if has_e3
            && has_e2
            && let Err(err) = conn
                .write_characteristic(
                    &cfg.service_uuid,
                    &cfg.e2_write_uuid,
                    &[0x00],
                    true,
                    cfg.force_pairing_timeout,
                )
                .await
        {
            let _ = conn.disconnect().await;
            return Err(err);
        }

        Ok(Self {
            conn,
            cfg,
            mtu,
            has_e1,
            has_e2,
            has_e3,
            has_e4,
            rx_queue: VecDeque::with_capacity(BROTHER_E4_RX_QUEUE_CAPACITY),
        })
    }

    pub fn negotiated_mtu(&self) -> u16 {
        self.mtu
    }

    pub fn uses_wor_e3(&self) -> bool {
        self.has_e3
    }

    pub fn uses_notify_e4(&self) -> bool {
        self.has_e4
    }

    fn push_rx_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.rx_queue.len() >= BROTHER_E4_RX_QUEUE_CAPACITY {
                self.rx_queue.pop_front();
            }
            self.rx_queue.push_back(b);
        }
    }

    fn pop_rx_bytes(&mut self, max_len: usize) -> Vec<u8> {
        let take = self.rx_queue.len().min(max_len);
        let mut out = Vec::with_capacity(take);
        for _ in 0..take {
            if let Some(b) = self.rx_queue.pop_front() {
                out.push(b);
            }
        }
        out
    }

    async fn write_via_e3_wor(&mut self, data: &[u8], timeout: Duration) -> ChannelResult<usize> {
        let e3_uuid = self
            .cfg
            .e3_wor_ack_uuid
            .clone()
            .ok_or_else(|| ChannelError::Io("缺少 E3 特征".into()))?;
        let (mtu_data_size, max_burst_payload) = brother_wor_burst_geometry(self.mtu);
        let base_ack_timeout = if data.len() <= BROTHER_SMALL_WRITE_THRESHOLD {
            self.cfg.small_ack_timeout
        } else {
            self.cfg.large_ack_timeout
        };
        let overall_deadline = Instant::now() + timeout;

        for burst in data.chunks(max_burst_payload) {
            let (framed, _mtu_count) = build_brother_wor_burst(burst, mtu_data_size);
            for packet in framed.chunks(mtu_data_size) {
                let Some(rem) = overall_deadline.checked_duration_since(Instant::now()) else {
                    return Err(ChannelError::Timeout);
                };
                self.conn
                    .write_characteristic(&self.cfg.service_uuid, &e3_uuid, packet, false, rem)
                    .await
                    .map_err(|e| e.to_channel_error())?;
            }

            let ack_deadline = (Instant::now() + base_ack_timeout).min(overall_deadline);
            self.wait_e3_ack(&e3_uuid, ack_deadline).await?;
        }

        Ok(data.len())
    }

    async fn wait_e3_ack(&mut self, e3_uuid: &str, deadline: Instant) -> ChannelResult<()> {
        loop {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ChannelError::Timeout);
            };
            if rem.is_zero() {
                return Err(ChannelError::Timeout);
            }
            let notif = self
                .conn
                .recv_notification(rem)
                .await
                .map_err(|e| e.to_channel_error())?;
            if uuid_eq(&notif.characteristic_uuid, e3_uuid) {
                if notif.data.len() >= 3 && notif.data[0..2] == BROTHER_WOR_MAGIC {
                    match notif.data[2] {
                        BROTHER_WOR_ACK_OK => return Ok(()),
                        BROTHER_WOR_ACK_ERR => {
                            return Err(ChannelError::Io("设备拒绝蓝牙写入（ACK 错误）".into()));
                        }
                        other => {
                            return Err(ChannelError::Io(format!(
                                "蓝牙写入收到未知确认码 0x{other:02X}"
                            )));
                        }
                    }
                }
            } else if self
                .cfg
                .e4_notify_uuid
                .as_deref()
                .is_some_and(|u| uuid_eq(&notif.characteristic_uuid, u))
            {
                // Preserve any interleaved E4 status notification bytes.
                self.push_rx_bytes(&notif.data);
            }
        }
    }

    async fn write_via_e2_wwr(&mut self, data: &[u8], timeout: Duration) -> ChannelResult<usize> {
        let chunk_size = usize::from(self.mtu).saturating_sub(3).max(20);
        let deadline = Instant::now() + timeout;
        for chunk in data.chunks(chunk_size) {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ChannelError::Timeout);
            };
            self.conn
                .write_characteristic(
                    &self.cfg.service_uuid,
                    &self.cfg.e2_write_uuid,
                    chunk,
                    true,
                    rem,
                )
                .await
                .map_err(|e| e.to_channel_error())?;
        }
        Ok(data.len())
    }

    async fn read_via_e4_notify(
        &mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelResult<Vec<u8>> {
        if !self.rx_queue.is_empty() {
            return Ok(self.pop_rx_bytes(max_len));
        }
        let e4_uuid = self
            .cfg
            .e4_notify_uuid
            .clone()
            .ok_or_else(|| ChannelError::Io("缺少 E4 特征".into()))?;
        let deadline = Instant::now() + timeout;
        loop {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ChannelError::Timeout);
            };
            if rem.is_zero() {
                return Err(ChannelError::Timeout);
            }
            let notif = self
                .conn
                .recv_notification(rem)
                .await
                .map_err(|e| e.to_channel_error())?;
            if uuid_eq(&notif.characteristic_uuid, &e4_uuid) && !notif.data.is_empty() {
                self.push_rx_bytes(&notif.data);
                return Ok(self.pop_rx_bytes(max_len));
            }
        }
    }

    async fn read_via_e1_poll(
        &mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelResult<Vec<u8>> {
        if !self.rx_queue.is_empty() {
            return Ok(self.pop_rx_bytes(max_len));
        }
        let deadline = Instant::now() + timeout;
        loop {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ChannelError::Timeout);
            };
            if rem.is_zero() {
                return Err(ChannelError::Timeout);
            }
            match self
                .conn
                .read_characteristic(&self.cfg.service_uuid, &self.cfg.e1_read_uuid, rem)
                .await
            {
                Ok(bytes) if !bytes.is_empty() => {
                    self.push_rx_bytes(&bytes);
                    return Ok(self.pop_rx_bytes(max_len));
                }
                Ok(_) | Err(BleError::GattStatus(BROTHER_E1_NO_DATA_STATUS)) => {
                    let Some(after_rem) = deadline.checked_duration_since(Instant::now()) else {
                        return Err(ChannelError::Timeout);
                    };
                    if after_rem.is_zero() {
                        return Err(ChannelError::Timeout);
                    }
                    tokio::time::sleep(self.cfg.e1_poll_interval.min(after_rem)).await;
                }
                Err(err) => return Err(err.to_channel_error()),
            }
        }
    }
}

async fn connect_with_retries(
    backend: &dyn BleBackend,
    device_key: &str,
    cfg: &BrotherBleGattConfig,
) -> BleResult<Box<dyn BleGattConnection>> {
    let attempts = cfg.connect_retries.max(1);
    let mut last_err = BleError::Timeout;
    for attempt in 0..attempts {
        match backend.connect_gatt(device_key, cfg.connect_timeout).await {
            Ok(conn) => return Ok(conn),
            Err(err) => {
                let non_retryable = matches!(
                    err,
                    BleError::NotSupported
                        | BleError::NotFound
                        | BleError::PermissionDenied(_)
                        | BleError::PairingRequired
                );
                last_err = err;
                if non_retryable || attempt + 1 >= attempts {
                    break;
                }
                if !cfg.connect_retry_delay.is_zero() {
                    tokio::time::sleep(cfg.connect_retry_delay).await;
                }
            }
        }
    }
    Err(last_err)
}

type BleResult<T> = Result<T, BleError>;

impl ByteChannel for BrotherBleChannel {
    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>> {
        Box::pin(async move {
            if data.is_empty() {
                return Ok(0);
            }
            if self.has_e3 {
                self.write_via_e3_wor(data, timeout).await
            } else if self.has_e2 {
                self.write_via_e2_wwr(data, timeout).await
            } else {
                Err(ChannelError::Io("缺少 Brother BLE 写入特征".into()))
            }
        })
    }

    fn read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<Vec<u8>>> {
        Box::pin(async move {
            if max_len == 0 {
                return Ok(Vec::new());
            }
            if self.has_e4 {
                self.read_via_e4_notify(max_len, timeout).await
            } else if self.has_e1 {
                self.read_via_e1_poll(max_len, timeout).await
            } else {
                Err(ChannelError::Io("缺少 Brother BLE 读取特征".into()))
            }
        })
    }

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>> {
        Box::pin(async move {
            let short = Duration::from_secs(1);
            if self.has_e4
                && let Some(e4_uuid) = self.cfg.e4_notify_uuid.clone()
            {
                let _ = self
                    .conn
                    .disable_notify(
                        &self.cfg.service_uuid,
                        &e4_uuid,
                        self.cfg.cccd_uuid.as_deref(),
                        short,
                    )
                    .await;
            }
            if self.has_e3
                && let Some(e3_uuid) = self.cfg.e3_wor_ack_uuid.clone()
            {
                let _ = self
                    .conn
                    .disable_notify(
                        &self.cfg.service_uuid,
                        &e3_uuid,
                        self.cfg.cccd_uuid.as_deref(),
                        short,
                    )
                    .await;
            }
            let _ = self.conn.disconnect().await;
            Ok(())
        })
    }
}
