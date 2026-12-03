//! Epson Dialog SPS (DSPS) BLE GATT transport framing implementing [`ByteChannel`].
//!
//! Strictly follows official software behavior for `LW-C630`, `LW-Z730`, and `LW-C650`:
//! - Service UUID `0783b03e-8535-b5a0-7140-a304d2495cb7`:
//!   - TX write characteristic `...5cba`
//!   - RX Notify characteristic `...5cb8`
//!   - Flow Control Notify characteristic `...5cb9` (`0x01` = FLOW_ON, `0x02` = FLOW_OFF)
//!   - CCCD `00002902-0000-1000-8000-00805f9b34fb`
//! - Negotiate ATT MTU 247 (fallback to 23); effective ATT write payload is `mtu - 3` (min 20).
//! - Enable CCCD Notify on Flow Control and RX before sending commands.
//! - Pause TX immediately on `0x02` (`FLOW_OFF`); resume only after `0x01` (`FLOW_ON`) plus a
//!   35 ms stabilization delay, and pace ATT chunks according to `speed_type` (`0` = 45 ms for
//!   `LW-C630`/`LW-Z730`, `1` = 30 ms for `LW-C650`).

use crate::{
    ble::{BleBackend, BleError, BleGattConnection, DEFAULT_BLE_MTU, STANDARD_CCCD_UUID, uuid_eq},
    channel::{ByteChannel, ChannelError, ChannelFuture, ChannelResult},
};
use lp_agent_proto::CatalogBleRule;
use std::{collections::VecDeque, time::Duration};
use tokio::time::Instant;

/// DSPS Flow Control byte permitting TX writes (`XON`).
pub const DSPS_FLOW_ON: u8 = 0x01;
/// DSPS Flow Control byte pausing TX writes (`XOFF`).
pub const DSPS_FLOW_OFF: u8 = 0x02;

const MAX_RX_QUEUE_BYTES: usize = 4096;

/// Table-driven Epson DSPS BLE configuration constructed from a [`CatalogBleRule`].
#[derive(Debug, Clone)]
pub struct EpsonDspsConfig {
    pub service_uuid: String,
    pub tx_uuid: String,
    pub rx_uuid: String,
    pub flow_control_uuid: String,
    pub cccd_uuid: Option<String>,
    pub mtu_request: u16,
    pub speed_type: u8,
    pub connect_retries: u32,
    pub connect_timeout: Duration,
    pub connect_retry_delay: Duration,
    pub cccd_timeout: Duration,
    pub flow_on_resume_delay: Duration,
    pub write_pacing_delay: Duration,
}

impl EpsonDspsConfig {
    pub fn from_rule(rule: &CatalogBleRule) -> Result<Self, BleError> {
        let flow_control_uuid = rule
            .flow_control_uuid
            .clone()
            .ok_or_else(|| BleError::Io("机型缺少 BLE 流控特征配置".into()))?;
        let speed_type = rule.speed_type.unwrap_or(0);
        // Official mobile app paces DSPS chunks at 30–50 ms according to model speed profile.
        let write_pacing_delay = if speed_type >= 1 {
            Duration::from_millis(30)
        } else {
            Duration::from_millis(45)
        };
        Ok(Self {
            service_uuid: rule.service_uuid.clone(),
            tx_uuid: rule.tx_uuid.clone(),
            rx_uuid: rule.rx_uuid.clone(),
            flow_control_uuid,
            cccd_uuid: rule
                .cccd_uuid
                .clone()
                .or_else(|| Some(STANDARD_CCCD_UUID.to_owned())),
            mtu_request: rule.mtu_request.unwrap_or(247),
            speed_type,
            connect_retries: 2,
            connect_timeout: Duration::from_secs(10),
            connect_retry_delay: Duration::from_millis(200),
            cccd_timeout: Duration::from_secs(5),
            flow_on_resume_delay: Duration::from_millis(35),
            write_pacing_delay,
        })
    }

    pub fn with_speed_type(mut self, speed_type: u8) -> Self {
        self.speed_type = speed_type;
        if !self.write_pacing_delay.is_zero() {
            self.write_pacing_delay = if speed_type >= 1 {
                Duration::from_millis(30)
            } else {
                Duration::from_millis(45)
            };
        }
        self
    }

    pub fn with_mtu_request(mut self, mtu: u16) -> Self {
        self.mtu_request = mtu;
        self
    }

    pub fn fast_for_tests(mut self) -> Self {
        self.connect_timeout = Duration::from_secs(1);
        self.connect_retry_delay = Duration::from_millis(5);
        self.cccd_timeout = Duration::from_secs(1);
        self.flow_on_resume_delay = Duration::from_millis(10);
        self.write_pacing_delay = Duration::ZERO;
        self
    }
}

/// Effective ATT write payload size (`mtu - 3`, minimum 20 bytes).
pub fn epson_dsps_att_payload_size(mtu: u16) -> usize {
    usize::from(mtu).saturating_sub(3).max(20)
}

/// Active Epson DSPS BLE GATT [`ByteChannel`] session.
pub struct EpsonDspsChannel {
    conn: Box<dyn BleGattConnection>,
    cfg: EpsonDspsConfig,
    mtu: u16,
    tx_with_response: bool,
    flow_paused: bool,
    resume_after: Option<Instant>,
    last_write_at: Option<Instant>,
    rx_queue: VecDeque<u8>,
}

impl EpsonDspsChannel {
    /// Connects to `device_key`, negotiates MTU, subscribes to Flow Control and RX Notify, and
    /// returns a ready-to-use bidirectional [`ByteChannel`].
    pub async fn open(
        backend: &dyn BleBackend,
        device_key: &str,
        cfg: EpsonDspsConfig,
    ) -> Result<Self, BleError> {
        let mut conn = connect_with_retries(backend, device_key, &cfg).await?;

        let mtu = match conn.request_mtu(cfg.mtu_request, cfg.connect_timeout).await {
            Ok(negotiated) if negotiated >= DEFAULT_BLE_MTU => negotiated,
            _ => DEFAULT_BLE_MTU,
        };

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

        let tx_char = chars.iter().find(|c| uuid_eq(&c.uuid, &cfg.tx_uuid));
        let has_rx = chars.iter().any(|c| uuid_eq(&c.uuid, &cfg.rx_uuid));
        let has_fc = chars
            .iter()
            .any(|c| uuid_eq(&c.uuid, &cfg.flow_control_uuid));

        let Some(tx_info) = tx_char else {
            let _ = conn.disconnect().await;
            return Err(BleError::Io("未发现 Epson BLE 写入特征".into()));
        };
        if !has_rx || !has_fc {
            let _ = conn.disconnect().await;
            return Err(BleError::Io("未发现完整的 Epson BLE 通知与流控特征".into()));
        }

        // Standard DSPS TX uses Write-Without-Response; fall back to Write-With-Response only if
        // the characteristic advertises `write` exclusively.
        let tx_with_response =
            !tx_info.properties.write_without_response && tx_info.properties.write;

        if let Err(err) = conn
            .enable_notify(
                &cfg.service_uuid,
                &cfg.flow_control_uuid,
                cfg.cccd_uuid.as_deref(),
                cfg.cccd_timeout,
            )
            .await
        {
            let _ = conn.disconnect().await;
            return Err(err);
        }

        if let Err(err) = conn
            .enable_notify(
                &cfg.service_uuid,
                &cfg.rx_uuid,
                cfg.cccd_uuid.as_deref(),
                cfg.cccd_timeout,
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
            tx_with_response,
            flow_paused: false,
            resume_after: None,
            last_write_at: None,
            rx_queue: VecDeque::with_capacity(512),
        })
    }

    pub fn negotiated_mtu(&self) -> u16 {
        self.mtu
    }

    pub fn is_flow_paused(&self) -> bool {
        self.flow_paused
    }

    fn apply_notification(&mut self, char_uuid: &str, data: &[u8]) {
        if uuid_eq(char_uuid, &self.cfg.flow_control_uuid) {
            for &b in data {
                match b {
                    DSPS_FLOW_OFF => {
                        self.flow_paused = true;
                        self.resume_after = None;
                    }
                    DSPS_FLOW_ON => {
                        self.flow_paused = false;
                        if !self.cfg.flow_on_resume_delay.is_zero() {
                            self.resume_after =
                                Some(Instant::now() + self.cfg.flow_on_resume_delay);
                        }
                    }
                    _ => {}
                }
            }
        } else if uuid_eq(char_uuid, &self.cfg.rx_uuid) {
            for &b in data {
                if self.rx_queue.len() >= MAX_RX_QUEUE_BYTES {
                    self.rx_queue.pop_front();
                }
                self.rx_queue.push_back(b);
            }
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

    async fn drain_pending_notifications(&mut self) -> ChannelResult<()> {
        for _ in 0..64 {
            match self.conn.recv_notification(Duration::ZERO).await {
                Ok(notif) => self.apply_notification(&notif.characteristic_uuid, &notif.data),
                Err(BleError::Timeout) => break,
                Err(err) => return Err(err.to_channel_error()),
            }
        }
        Ok(())
    }

    async fn wait_for_flow_ready(&mut self, deadline: Instant) -> ChannelResult<()> {
        self.drain_pending_notifications().await?;
        while self.flow_paused {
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
            self.apply_notification(&notif.characteristic_uuid, &notif.data);
        }
        if let Some(resume_at) = self.resume_after.take() {
            let now = Instant::now();
            if resume_at > now {
                let wait = resume_at - now;
                let Some(rem) = deadline.checked_duration_since(now) else {
                    return Err(ChannelError::Timeout);
                };
                if wait > rem {
                    return Err(ChannelError::Timeout);
                }
                tokio::time::sleep(wait).await;
                self.drain_pending_notifications().await?;
                if self.flow_paused {
                    return Box::pin(self.wait_for_flow_ready(deadline)).await;
                }
            }
        }
        Ok(())
    }
}

async fn connect_with_retries(
    backend: &dyn BleBackend,
    device_key: &str,
    cfg: &EpsonDspsConfig,
) -> Result<Box<dyn BleGattConnection>, BleError> {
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

impl ByteChannel for EpsonDspsChannel {
    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>> {
        Box::pin(async move {
            if data.is_empty() {
                return Ok(0);
            }
            let att_payload = epson_dsps_att_payload_size(self.mtu);
            let deadline = Instant::now() + timeout;

            for chunk in data.chunks(att_payload) {
                self.wait_for_flow_ready(deadline).await?;

                if !self.cfg.write_pacing_delay.is_zero()
                    && let Some(prev) = self.last_write_at
                {
                    let next_allowed = prev + self.cfg.write_pacing_delay;
                    let now = Instant::now();
                    if next_allowed > now {
                        let wait = next_allowed - now;
                        let Some(rem) = deadline.checked_duration_since(now) else {
                            return Err(ChannelError::Timeout);
                        };
                        if wait > rem {
                            return Err(ChannelError::Timeout);
                        }
                        tokio::time::sleep(wait).await;
                        // Re-check flow control after pacing sleep in case XOFF arrived.
                        self.wait_for_flow_ready(deadline).await?;
                    }
                }

                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    return Err(ChannelError::Timeout);
                };
                self.conn
                    .write_characteristic(
                        &self.cfg.service_uuid,
                        &self.cfg.tx_uuid,
                        chunk,
                        self.tx_with_response,
                        rem,
                    )
                    .await
                    .map_err(|e| e.to_channel_error())?;
                self.last_write_at = Some(Instant::now());
            }

            Ok(data.len())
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
                let notif = self
                    .conn
                    .recv_notification(rem)
                    .await
                    .map_err(|e| e.to_channel_error())?;
                self.apply_notification(&notif.characteristic_uuid, &notif.data);
                if !self.rx_queue.is_empty() {
                    return Ok(self.pop_rx_bytes(max_len));
                }
            }
        })
    }

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>> {
        Box::pin(async move {
            let short = Duration::from_secs(1);
            let _ = self
                .conn
                .disable_notify(
                    &self.cfg.service_uuid,
                    &self.cfg.rx_uuid,
                    self.cfg.cccd_uuid.as_deref(),
                    short,
                )
                .await;
            let _ = self
                .conn
                .disable_notify(
                    &self.cfg.service_uuid,
                    &self.cfg.flow_control_uuid,
                    self.cfg.cccd_uuid.as_deref(),
                    short,
                )
                .await;
            let _ = self.conn.disconnect().await;
            Ok(())
        })
    }
}
