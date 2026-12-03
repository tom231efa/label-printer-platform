//! NIC-bound TCP and UDP sockets for Wi-Fi Direct (SoftAP) printer communication.
//!
//! Every packet sent to a Wi-Fi Direct printer is pinned directly to the dedicated secondary Wi-Fi
//! adapter from its [`WifiLease`] so traffic never falls back to the OS routing table even when
//! the printer SoftAP subnet overlaps the office LAN (for example both using the same `/24` prefix):
//! - **Windows**: sets `IP_UNICAST_IF` (`if_index.to_be()`, network byte order) before binding the
//!   socket to `(lease.local_ip, 0)`.
//! - **Linux**: applies `SO_BINDTODEVICE` (`interface_name`) before binding to
//!   `(lease.local_ip, 0)`, gracefully falling back to local-IP binding when running on kernels
//!   older than 5.7 without `CAP_NET_RAW`.
//! - **mDNS**: additionally sets `IP_MULTICAST_IF` to `lease.local_ip` on the secondary adapter.
//! - **Loopback mock leases** (`local_ip.is_loopback()` or `mock_endpoints.is_some()`): skips OS
//!   NIC pinning and binds directly to the loopback address for deterministic in-process tests.

use crate::{
    channel::{ByteChannel, ChannelError, ChannelFuture, ChannelResult},
    wifi::{WifiLease, permit::WifiPermitLease},
};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpSocket, TcpStream, UdpSocket},
    time::{Instant, timeout},
};

const PERMITTED_TCP_WRITE_CHUNK_BYTES: usize = 8 * 1024;

fn check_permit_channel(permit: &WifiPermitLease) -> ChannelResult<()> {
    permit.check().map_err(|_| ChannelError::Detached)
}

fn check_permit_io(permit: &WifiPermitLease) -> io::Result<()> {
    permit
        .check()
        .map_err(|err| io::Error::new(io::ErrorKind::PermissionDenied, err.to_string()))
}

/// Returns `true` when `lease` targets in-process loopback mock endpoints instead of a real NIC.
pub fn is_loopback_test_lease(lease: &WifiLease) -> bool {
    lease.local_ip.is_loopback() || lease.mock_endpoints.is_some()
}

/// Resolves the target TCP port, honoring loopback mock overrides when present.
pub fn resolve_tcp_port(lease: &WifiLease, default_port: u16) -> u16 {
    lease
        .mock_endpoints
        .as_ref()
        .and_then(|m| m.tcp_port)
        .unwrap_or(default_port)
}

/// Resolves the target UDP port (Epson TPRT), honoring loopback mock overrides when present.
pub fn resolve_udp_port(lease: &WifiLease, default_port: u16) -> u16 {
    lease
        .mock_endpoints
        .as_ref()
        .and_then(|m| m.udp_port)
        .unwrap_or(default_port)
}

/// Resolves the target SNMP UDP port (default `161`), honoring loopback mock overrides when present.
pub fn resolve_snmp_port(lease: &WifiLease) -> u16 {
    lease
        .mock_endpoints
        .as_ref()
        .and_then(|m| m.snmp_port)
        .unwrap_or(crate::wifi::snmp::SNMP_DEFAULT_PORT)
}

/// Pins an unconnected IPv4 [`socket2::Socket`] to the secondary Wi-Fi adapter described by
/// `lease` and binds its local IPv4 source address to `(lease.local_ip, 0)`.
pub fn bind_socket_to_lease(socket: &Socket, lease: &WifiLease) -> io::Result<()> {
    if lease.local_ip.is_unspecified() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "副网卡未分配有效本地 IPv4 地址",
        ));
    }

    if !is_loopback_test_lease(lease) {
        bind_os_interface(socket, lease)?;
    }

    let local = SocketAddrV4::new(lease.local_ip, 0);
    socket.bind(&SockAddr::from(local))
}

#[cfg(target_os = "linux")]
fn bind_os_interface(socket: &Socket, lease: &WifiLease) -> io::Result<()> {
    use crate::agent_warn;
    use std::num::NonZeroU32;

    let iface = lease
        .interface_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let trimmed = lease.nic_id.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        });

    if let Some(ifname) = iface {
        match socket.bind_device(Some(ifname.as_bytes())) {
            Ok(()) => return Ok(()),
            Err(err)
                if err.kind() == io::ErrorKind::PermissionDenied
                    || err.raw_os_error() == Some(libc::EPERM) =>
            {
                agent_warn!(
                    "wifi",
                    "SO_BINDTODEVICE 权限受限，回退本地 IP 绑定 nic={} local_ip={} reason={err}",
                    ifname,
                    lease.local_ip
                );
                return Ok(());
            }
            Err(err) => return Err(err),
        }
    }

    if let Some(if_index) = lease.if_index.and_then(NonZeroU32::new) {
        match socket.bind_device_by_index_v4(Some(if_index)) {
            Ok(()) => {}
            Err(err)
                if err.kind() == io::ErrorKind::PermissionDenied
                    || err.raw_os_error() == Some(libc::EPERM) =>
            {
                agent_warn!(
                    "wifi",
                    "网卡索引绑定权限受限，回退本地 IP 绑定 if_index={} local_ip={} reason={err}",
                    if_index,
                    lease.local_ip
                );
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn bind_os_interface(socket: &Socket, lease: &WifiLease) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        IP_UNICAST_IF, IPPROTO_IP, SOCKET, SOCKET_ERROR, WSAGetLastError, setsockopt,
    };

    if let Some(if_index) = lease.if_index.filter(|&idx| idx != 0) {
        // Per WinSock IP_UNICAST_IF specification, IPv4 interface index MUST be in network byte order.
        let net_if_index = if_index.to_be();
        let rc = unsafe {
            setsockopt(
                socket.as_raw_socket() as SOCKET,
                IPPROTO_IP,
                IP_UNICAST_IF,
                (&raw const net_if_index).cast::<u8>(),
                std::mem::size_of::<u32>() as i32,
            )
        };
        if rc == SOCKET_ERROR {
            let code = unsafe { WSAGetLastError() };
            return Err(io::Error::from_raw_os_error(code));
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn bind_os_interface(_socket: &Socket, _lease: &WifiLease) -> io::Result<()> {
    Ok(())
}

/// Opens a non-blocking TCP connection to `(target_ip, port)` strictly pinned to `lease`'s
/// secondary Wi-Fi NIC and gated by `permit`.
pub async fn connect_tcp_bound(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    port: u16,
    connect_timeout: Duration,
    permit: &WifiPermitLease,
) -> ChannelResult<TcpStream> {
    check_permit_channel(permit)?;
    if port == 0 {
        return Err(ChannelError::Io("目标 TCP 端口无效".into()));
    }
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))
        .map_err(map_io_to_channel_error)?;
    socket
        .set_nonblocking(true)
        .map_err(map_io_to_channel_error)?;
    let _ = socket.set_tcp_nodelay(true);
    bind_socket_to_lease(&socket, lease).map_err(map_io_to_channel_error)?;

    let std_stream: std::net::TcpStream = socket.into();
    let tokio_socket = TcpSocket::from_std_stream(std_stream);
    let target = SocketAddr::V4(SocketAddrV4::new(target_ip, port));

    let stream = tokio::select! {
        biased;
        _ = permit.wait_revoked() => return Err(ChannelError::Detached),
        res = timeout(connect_timeout, tokio_socket.connect(target)) => {
            res.map_err(|_| ChannelError::Timeout)?
                .map_err(map_io_to_channel_error)?
        }
    };
    check_permit_channel(permit)?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Creates a connected IPv4 UDP socket to `(target_ip, port)` strictly pinned to `lease`'s
/// secondary Wi-Fi NIC and gated by `permit` (used by SNMPv1 and Epson TPRT).
pub async fn bind_udp_bound(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    port: u16,
    permit: &WifiPermitLease,
) -> io::Result<UdpSocket> {
    check_permit_io(permit)?;
    if port == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "目标 UDP 端口无效",
        ));
    }
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_nonblocking(true)?;
    bind_socket_to_lease(&socket, lease)?;

    let std_udp: std::net::UdpSocket = socket.into();
    let udp = UdpSocket::from_std(std_udp)?;
    tokio::select! {
        biased;
        err = permit.wait_revoked() => {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, err.to_string()));
        }
        res = udp.connect(SocketAddr::V4(SocketAddrV4::new(target_ip, port))) => res?,
    }
    check_permit_io(permit)?;
    Ok(udp)
}

/// Creates an unconnected IPv4 UDP socket pinned to `lease`'s secondary Wi-Fi NIC with
/// `IP_MULTICAST_IF = lease.local_ip` for single-shot mDNS printer IP discovery, gated by `permit`.
pub fn bind_mdns_udp_bound(lease: &WifiLease, permit: &WifiPermitLease) -> io::Result<UdpSocket> {
    check_permit_io(permit)?;
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_nonblocking(true)?;
    bind_socket_to_lease(&socket, lease)?;
    socket.set_multicast_if_v4(&lease.local_ip)?;
    let _ = socket.set_multicast_ttl_v4(255);
    let std_udp: std::net::UdpSocket = socket.into();
    UdpSocket::from_std(std_udp)
}

/// Maps a standard socket [`io::Error`] into a transport-independent [`ChannelError`].
pub fn map_io_to_channel_error(err: io::Error) -> ChannelError {
    match err.kind() {
        io::ErrorKind::TimedOut => ChannelError::Timeout,
        io::ErrorKind::ConnectionRefused => ChannelError::ConnectRefused,
        io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::NotConnected
        | io::ErrorKind::UnexpectedEof
        | io::ErrorKind::NetworkUnreachable
        | io::ErrorKind::HostUnreachable => ChannelError::Detached,
        io::ErrorKind::PermissionDenied => ChannelError::PermissionDenied,
        _ => ChannelError::Io(err.to_string()),
    }
}

/// Writes `bytes` completely to `stream` in bounded chunks and flushes within `limit`,
/// checking `permit` before every chunk and aborting immediately on permit revocation.
pub async fn write_tcp_all_flushed(
    stream: &mut TcpStream,
    bytes: &[u8],
    limit: Duration,
    permit: &WifiPermitLease,
) -> ChannelResult<()> {
    check_permit_channel(permit)?;
    let deadline = Instant::now() + limit;
    for chunk in bytes.chunks(PERMITTED_TCP_WRITE_CHUNK_BYTES) {
        check_permit_channel(permit)?;
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ChannelError::Timeout);
        };
        if remaining.is_zero() {
            return Err(ChannelError::Timeout);
        }
        tokio::select! {
            biased;
            _ = permit.wait_revoked() => return Err(ChannelError::Detached),
            res = timeout(remaining, stream.write_all(chunk)) => {
                res.map_err(|_| ChannelError::Timeout)?
                    .map_err(map_io_to_channel_error)?;
            }
        }
    }
    check_permit_channel(permit)?;
    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
        return Err(ChannelError::Timeout);
    };
    tokio::select! {
        biased;
        _ = permit.wait_revoked() => return Err(ChannelError::Detached),
        res = timeout(remaining, stream.flush()) => {
            res.map_err(|_| ChannelError::Timeout)?
                .map_err(map_io_to_channel_error)?;
        }
    }
    check_permit_channel(permit)?;
    Ok(())
}

/// Reads from `stream` into `buf` within `limit`, checking `permit` before starting and aborting
/// immediately on permit revocation.
pub async fn read_tcp_permitted(
    stream: &mut TcpStream,
    buf: &mut [u8],
    limit: Duration,
    permit: &WifiPermitLease,
) -> ChannelResult<usize> {
    check_permit_channel(permit)?;
    let n = tokio::select! {
        biased;
        _ = permit.wait_revoked() => return Err(ChannelError::Detached),
        res = timeout(limit, stream.read(buf)) => {
            res.map_err(|_| ChannelError::Timeout)?
                .map_err(map_io_to_channel_error)?
        }
    };
    check_permit_channel(permit)?;
    if n == 0 {
        return Err(ChannelError::Detached);
    }
    Ok(n)
}

/// Bidirectional [`ByteChannel`] backed by a NIC-bound [`TcpStream`] gated by a revocable permit.
///
/// Reused by Brother two-way TCP 9100 fallback sessions (`brother`, `brother_ql`, `brother_ql2`,
/// `brother_tdrj`) and Epson Wi-Fi Direct TCP 9100 data transfers.
pub struct TcpByteChannel {
    stream: TcpStream,
    permit: WifiPermitLease,
}

impl TcpByteChannel {
    pub fn new(stream: TcpStream, permit: WifiPermitLease) -> Self {
        Self { stream, permit }
    }

    pub fn into_inner(self) -> TcpStream {
        self.stream
    }
}

impl ByteChannel for TcpByteChannel {
    fn read<'a>(
        &'a mut self,
        max_len: usize,
        limit: Duration,
    ) -> ChannelFuture<'a, ChannelResult<Vec<u8>>> {
        Box::pin(async move {
            let cap = max_len.clamp(1, 64 * 1024);
            let mut buf = vec![0u8; cap];
            let n = read_tcp_permitted(&mut self.stream, &mut buf, limit, &self.permit).await?;
            buf.truncate(n);
            Ok(buf)
        })
    }

    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        limit: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>> {
        Box::pin(async move {
            write_tcp_all_flushed(&mut self.stream, data, limit, &self.permit).await?;
            Ok(data.len())
        })
    }

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>> {
        Box::pin(async move {
            let _ = self.stream.shutdown().await;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wifi::MockWifiEndpoints;
    use tokio::net::TcpListener;

    fn loopback_lease(tcp_port: Option<u16>, udp_port: Option<u16>) -> WifiLease {
        WifiLease {
            nic_id: "wlan-test".into(),
            interface_name: Some("wlan-test".into()),
            if_index: Some(99),
            ssid: "DIRECT-00001_QL-810W".into(),
            bssid: Some("02:00:00:00:01:01".into()),
            local_ip: Ipv4Addr::LOCALHOST,
            prefix_len: 24,
            dhcp_server_ip: Some(Ipv4Addr::LOCALHOST),
            gateway_ip: None,
            mock_endpoints: Some(MockWifiEndpoints {
                tcp_port,
                udp_port,
                snmp_port: None,
            }),
        }
    }

    #[tokio::test]
    async fn bound_tcp_and_udp_roundtrip_over_loopback_lease() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = listener.local_addr().unwrap().port();
        let udp_srv = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let udp_port = udp_srv.local_addr().unwrap().port();
        let lease = loopback_lease(Some(tcp_port), Some(udp_port));

        let tcp_task = tokio::spawn(async move {
            let (mut s, peer) = listener.accept().await.unwrap();
            assert_eq!(peer.ip(), Ipv4Addr::LOCALHOST);
            let mut buf = [0u8; 4];
            s.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"PING");
            s.write_all(b"PONG").await.unwrap();
        });

        let permit = WifiPermitLease::always_valid_for_unit_tests(&lease.nic_id);
        let stream = connect_tcp_bound(
            &lease,
            Ipv4Addr::LOCALHOST,
            resolve_tcp_port(&lease, 9100),
            Duration::from_secs(2),
            &permit,
        )
        .await
        .unwrap();
        assert_eq!(stream.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
        let mut ch = TcpByteChannel::new(stream, permit.clone());
        ch.write(b"PING", Duration::from_secs(2)).await.unwrap();
        let reply = ch.read(16, Duration::from_secs(2)).await.unwrap();
        assert_eq!(reply, b"PONG");
        ch.close().await.unwrap();
        tcp_task.await.unwrap();

        let udp_task = tokio::spawn(async move {
            let mut buf = [0u8; 16];
            let (n, from) = udp_srv.recv_from(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], b"HELLO");
            udp_srv.send_to(b"WORLD", from).await.unwrap();
        });
        let udp = bind_udp_bound(
            &lease,
            Ipv4Addr::LOCALHOST,
            resolve_udp_port(&lease, 9100),
            &permit,
        )
        .await
        .unwrap();
        assert_eq!(udp.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
        udp.send(b"HELLO").await.unwrap();
        let mut recv_buf = [0u8; 16];
        let n = udp.recv(&mut recv_buf).await.unwrap();
        assert_eq!(&recv_buf[..n], b"WORLD");
        udp_task.await.unwrap();
    }

    #[test]
    fn rejects_unspecified_local_ip() {
        let mut lease = loopback_lease(None, None);
        lease.local_ip = Ipv4Addr::UNSPECIFIED;
        let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
        assert!(bind_socket_to_lease(&sock, &lease).is_err());
    }
}
