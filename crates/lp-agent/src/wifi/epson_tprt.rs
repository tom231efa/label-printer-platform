//! Epson LabelWorks UDP 9100 TPRT control/status client bound to a secondary Wi-Fi NIC.
//!
//! Wire framing matches `src/protocol/epson.rs` byte-for-byte:
//! - Request: 32 bytes (`b"TPRT"` + 4 zero bytes + version `1` BE + header_len `32` BE +
//!   `command` BE + 4 zero bytes + 8-byte session id `[local_ipv4, millis_since_midnight_be]`).
//! - Response: 32-byte header (`b"tprt\0\0\0\0"` + version `1` BE + header_len `32` BE +
//!   echoed `command` BE + `payload_size` BE + echoed 8-byte session id) + `payload_size` bytes.

use crate::wifi::{
    WifiLease,
    net_socket::{bind_udp_bound, resolve_udp_port},
    permit::WifiPermitLease,
};
use lp_agent_proto::ErrorCode;
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use thiserror::Error;
use tokio::{
    net::UdpSocket,
    time::{Instant, timeout},
};

/// Default UDP port for Epson LabelWorks TPRT control/status queries.
pub const EPSON_TPRT_PORT: u16 = 9100;
/// TPRT command: read raw status (`status_length` bytes).
pub const CMD_GET_STATUS: u32 = 1;
/// TPRT command: claim exclusive ownership (returns 3 bytes; `reply[1] == 0` means granted).
pub const CMD_CLAIM_OWNERSHIP: u32 = 2;
/// TPRT command: release exclusive ownership.
pub const CMD_RELEASE_OWNERSHIP: u32 = 3;
/// TPRT command: confirm/refresh ownership before sending print groups.
pub const CMD_CONFIRM_OWNERSHIP: u32 = 4;
/// TPRT command: read 64-byte printer model + device name block (`CMD_GET_LW_INFO`).
pub const CMD_GET_INFO: u32 = 5;
/// TPRT command: query port ready status (returns 1 byte; bit `0x10` means ready).
pub const CMD_PORT_STATUS: u32 = 0x100;
/// TPRT command: soft-reset print port before sending a print/feed group (returns 0 bytes).
pub const CMD_PORT_RESET: u32 = 0x101;

/// Errors returned by [`EpsonTprtClient`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EpsonTprtError {
    #[error("设备正被占用")]
    Busy,
    #[error("设备响应超时")]
    Timeout,
    #[error("无线直连通信已断开：{0}")]
    Disconnected(String),
    #[error("{0}")]
    InvalidResponse(String),
    #[error("通信错误：{0}")]
    Io(String),
}

impl EpsonTprtError {
    pub fn to_error_code(&self) -> ErrorCode {
        match self {
            Self::Busy => ErrorCode::DeviceBusyExternal,
            Self::Timeout => ErrorCode::DeviceTimeout,
            Self::Disconnected(_) => ErrorCode::DeviceDetached,
            Self::InvalidResponse(_) | Self::Io(_) => ErrorCode::DeviceIoError,
        }
    }

    pub const fn is_busy(&self) -> bool {
        matches!(self, Self::Busy)
    }

    pub const fn is_link_broken(&self) -> bool {
        matches!(self, Self::Disconnected(_) | Self::Timeout)
    }
}

/// Encodes a 32-byte Epson TPRT UDP request header matching `src/protocol/epson.rs::request`.
pub fn encode_tprt_request(command: u32, id: [u8; 8]) -> [u8; 32] {
    let mut packet = [0u8; 32];
    packet[..4].copy_from_slice(b"TPRT");
    packet[8..12].copy_from_slice(&1_u32.to_be_bytes());
    packet[12..16].copy_from_slice(&32_u32.to_be_bytes());
    packet[16..20].copy_from_slice(&command.to_be_bytes());
    packet[24..32].copy_from_slice(&id);
    packet
}

/// Validates and slices an Epson TPRT UDP response payload matching `src/protocol/epson.rs::response`.
pub fn decode_tprt_response<'a>(
    packet: &'a [u8],
    command: u32,
    id: &[u8; 8],
    expected_size: usize,
) -> Result<&'a [u8], EpsonTprtError> {
    if packet.len() != 32 + expected_size {
        return Err(EpsonTprtError::InvalidResponse("设备响应长度异常".into()));
    }
    if &packet[..8] != b"tprt\0\0\0\0" {
        return Err(EpsonTprtError::InvalidResponse("设备响应无效".into()));
    }
    if packet[8..12] != 1_u32.to_be_bytes() || packet[12..16] != 32_u32.to_be_bytes() {
        return Err(EpsonTprtError::InvalidResponse("设备响应格式不支持".into()));
    }
    if packet[16..20] != command.to_be_bytes() {
        return Err(EpsonTprtError::InvalidResponse("设备响应不匹配".into()));
    }
    if packet[20..24] != (expected_size as u32).to_be_bytes() {
        return Err(EpsonTprtError::InvalidResponse("设备响应长度异常".into()));
    }
    if &packet[24..32] != id {
        return Err(EpsonTprtError::InvalidResponse("设备响应不匹配".into()));
    }
    Ok(&packet[32..])
}

/// Extracts the reported model string from the 64-byte `CMD_GET_INFO` (CMD 5) response body.
/// Strips any leading `"EPSON "` vendor prefix and ignores the second 32-byte device name slot.
pub fn parse_epson_info_model(data: &[u8]) -> Result<String, EpsonTprtError> {
    if data.len() < 32 {
        return Err(EpsonTprtError::InvalidResponse("无法识别设备型号".into()));
    }
    let end = data[..32].iter().position(|&b| b == 0).unwrap_or(32);
    let text = std::str::from_utf8(&data[..end])
        .map_err(|_| EpsonTprtError::InvalidResponse("无法识别设备型号".into()))?
        .trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(EpsonTprtError::InvalidResponse("无法识别设备型号".into()));
    }
    Ok(text.strip_prefix("EPSON ").unwrap_or(text).to_owned())
}

/// NIC-bound Epson LabelWorks UDP 9100 TPRT client gated by a revocable permit.
pub struct EpsonTprtClient {
    socket: UdpSocket,
    id: [u8; 8],
    io_timeout: Duration,
    permit: WifiPermitLease,
}

impl EpsonTprtClient {
    /// Opens a NIC-bound UDP TPRT session targeting `(target_ip, udp_port)` on `lease`, gated by
    /// `permit`.
    pub async fn open_bound(
        lease: &WifiLease,
        target_ip: Ipv4Addr,
        default_udp_port: u16,
        io_timeout: Duration,
        permit: WifiPermitLease,
    ) -> Result<Self, EpsonTprtError> {
        permit
            .check()
            .map_err(|e| EpsonTprtError::Disconnected(e.to_string()))?;
        let port = resolve_udp_port(lease, default_udp_port);
        let socket = bind_udp_bound(lease, target_ip, port, &permit)
            .await
            .map_err(map_udp_io_err)?;
        let local_ip = match socket.local_addr().map_err(map_udp_io_err)? {
            SocketAddr::V4(v4) => *v4.ip(),
            SocketAddr::V6(_) => lease.local_ip,
        };
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| (d.as_millis() % 86_400_000) as u32)
            .unwrap_or(0);
        let mut id = [0u8; 8];
        id[..4].copy_from_slice(&local_ip.octets());
        id[4..].copy_from_slice(&millis.to_be_bytes());
        Ok(Self {
            socket,
            id,
            io_timeout: io_timeout.max(Duration::from_millis(100)),
            permit,
        })
    }

    /// Executes one TPRT UDP request/response exchange expecting `expected_size` payload bytes,
    /// checking the permit before sending and cancelling immediately on revocation.
    pub async fn query(
        &self,
        command: u32,
        expected_size: usize,
    ) -> Result<Vec<u8>, EpsonTprtError> {
        self.permit
            .check()
            .map_err(|e| EpsonTprtError::Disconnected(e.to_string()))?;
        let out = tokio::select! {
            biased;
            err = self.permit.wait_revoked() => {
                return Err(EpsonTprtError::Disconnected(err.to_string()));
            }
            res = timeout(self.io_timeout, async {
                let packet = encode_tprt_request(command, self.id);
                let sent = self.socket.send(&packet).await.map_err(map_udp_io_err)?;
                if sent != packet.len() {
                    return Err(EpsonTprtError::Io("发送请求失败".into()));
                }
                let mut buf = [0u8; 256];
                let count = self.socket.recv(&mut buf).await.map_err(map_udp_io_err)?;
                decode_tprt_response(&buf[..count], command, &self.id, expected_size).map(Vec::from)
            }) => res.map_err(|_| EpsonTprtError::Timeout)??,
        };
        self.permit
            .check()
            .map_err(|e| EpsonTprtError::Disconnected(e.to_string()))?;
        Ok(out)
    }

    /// Reads the reported model string via `CMD_GET_INFO` (CMD 5, 64-byte payload).
    pub async fn name(&self) -> Result<String, EpsonTprtError> {
        let data = self.query(CMD_GET_INFO, 64).await?;
        parse_epson_info_model(&data)
    }

    /// Reads the raw status block via `CMD_GET_STATUS` (CMD 1, `status_length` bytes).
    pub async fn raw_status(&self, status_length: u8) -> Result<Vec<u8>, EpsonTprtError> {
        self.query(CMD_GET_STATUS, usize::from(status_length)).await
    }

    /// Executes ownership claim (CMD 2), release (CMD 3), or confirm (CMD 4).
    pub async fn ownership(&self, command: u32) -> Result<(), EpsonTprtError> {
        let reply = self.query(command, 3).await?;
        if reply.len() < 2 {
            return Err(EpsonTprtError::InvalidResponse("占锁响应长度异常".into()));
        }
        if reply[1] != 0 {
            return Err(EpsonTprtError::Busy);
        }
        Ok(())
    }

    /// Sends soft reset (CMD `0x101`) and polls port status (CMD `0x100`) until bit `0x10` is set.
    pub async fn reset_and_wait_port(
        &self,
        port_ready_timeout: Duration,
        poll_interval: Duration,
    ) -> Result<(), EpsonTprtError> {
        let _ = self.query(CMD_PORT_RESET, 0).await?;
        let deadline = Instant::now() + port_ready_timeout.max(Duration::from_millis(50));
        let mut delay = poll_interval.max(Duration::from_millis(20));
        loop {
            let status = self.query(CMD_PORT_STATUS, 1).await?;
            if status.first().is_some_and(|b| b & 0x10 != 0) {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(EpsonTprtError::Timeout);
            }
            let step = delay.min(deadline.saturating_duration_since(now));
            self.permit
                .sleep_guarded(step)
                .await
                .map_err(|e| EpsonTprtError::Disconnected(e.to_string()))?;
            delay = (delay * 2).min(Duration::from_secs(1));
        }
    }
}

fn map_udp_io_err(err: std::io::Error) -> EpsonTprtError {
    match err.kind() {
        std::io::ErrorKind::TimedOut => EpsonTprtError::Timeout,
        std::io::ErrorKind::NetworkUnreachable
        | std::io::ErrorKind::HostUnreachable
        | std::io::ErrorKind::ConnectionReset
        | std::io::ErrorKind::ConnectionRefused
        | std::io::ErrorKind::NotConnected => EpsonTprtError::Disconnected(err.to_string()),
        _ => EpsonTprtError::Io(err.to_string()),
    }
}

/// Test helper: builds a valid Epson TPRT response frame answering `request` with `payload`.
#[cfg(test)]
pub(crate) fn build_tprt_test_reply(request: &[u8], payload: &[u8]) -> Vec<u8> {
    assert_eq!(request.len(), 32);
    assert_eq!(&request[..4], b"TPRT");
    let mut out = Vec::with_capacity(32 + payload.len());
    out.extend_from_slice(b"tprt\0\0\0\0");
    out.extend_from_slice(&1_u32.to_be_bytes());
    out.extend_from_slice(&32_u32.to_be_bytes());
    out.extend_from_slice(&request[16..20]);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&request[24..32]);
    out.extend_from_slice(payload);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wifi::MockWifiEndpoints;

    #[test]
    fn tprt_wire_encoding_matches_platform_spec() {
        let id = [192, 0, 2, 10, 0x01, 0x02, 0x03, 0x04];
        let req = encode_tprt_request(CMD_GET_INFO, id);
        assert_eq!(&req[..8], b"TPRT\0\0\0\0");
        assert_eq!(&req[8..12], &1_u32.to_be_bytes());
        assert_eq!(&req[12..16], &32_u32.to_be_bytes());
        assert_eq!(&req[16..20], &5_u32.to_be_bytes());
        assert_eq!(&req[20..24], &[0, 0, 0, 0]);
        assert_eq!(&req[24..32], &id);

        let mut info = [0u8; 64];
        info[..14].copy_from_slice(b"EPSON LW-Z5000");
        let reply = build_tprt_test_reply(&req, &info);
        let body = decode_tprt_response(&reply, CMD_GET_INFO, &id, 64).unwrap();
        assert_eq!(parse_epson_info_model(body).unwrap(), "LW-Z5000");
    }

    #[tokio::test]
    async fn tprt_client_executes_info_status_ownership_and_reset() {
        let srv = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = srv.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut buf = [0u8; 64];
            let mut port_polls = 0u8;
            for _ in 0..6 {
                let (n, from) = srv.recv_from(&mut buf).await.unwrap();
                let req = &buf[..n];
                let cmd = u32::from_be_bytes(req[16..20].try_into().unwrap());
                let payload: Vec<u8> = match cmd {
                    CMD_GET_INFO => {
                        let mut p = vec![0u8; 64];
                        p[..15].copy_from_slice(b"EPSON LW-Z5000X");
                        p
                    }
                    CMD_GET_STATUS => vec![0u8; 20],
                    CMD_CLAIM_OWNERSHIP | CMD_RELEASE_OWNERSHIP => vec![0x00, 0x00, 0x00],
                    CMD_PORT_RESET => Vec::new(),
                    CMD_PORT_STATUS => {
                        port_polls += 1;
                        vec![if port_polls >= 1 { 0x10 } else { 0x00 }]
                    }
                    other => panic!("unexpected cmd {other}"),
                };
                let reply = build_tprt_test_reply(req, &payload);
                srv.send_to(&reply, from).await.unwrap();
            }
        });

        let lease = WifiLease {
            nic_id: "wlan1".into(),
            interface_name: Some("wlan1".into()),
            if_index: Some(12),
            ssid: "DIRECT-Z5000-001".into(),
            bssid: None,
            local_ip: Ipv4Addr::LOCALHOST,
            prefix_len: 24,
            dhcp_server_ip: Some(Ipv4Addr::LOCALHOST),
            gateway_ip: None,
            mock_endpoints: Some(MockWifiEndpoints {
                tcp_port: None,
                udp_port: Some(port),
                snmp_port: None,
            }),
        };

        let client = EpsonTprtClient::open_bound(
            &lease,
            Ipv4Addr::LOCALHOST,
            9100,
            Duration::from_secs(2),
            WifiPermitLease::always_valid_for_unit_tests(&lease.nic_id),
        )
        .await
        .unwrap();
        assert_eq!(client.name().await.unwrap(), "LW-Z5000X");
        assert_eq!(client.raw_status(20).await.unwrap().len(), 20);
        client.ownership(CMD_CLAIM_OWNERSHIP).await.unwrap();
        client
            .reset_and_wait_port(Duration::from_secs(2), Duration::from_millis(10))
            .await
            .unwrap();
        client.ownership(CMD_RELEASE_OWNERSHIP).await.unwrap();
        task.await.unwrap();
    }
}
