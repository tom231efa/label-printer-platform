//! Test-only helpers for binding matched TCP and UDP sockets on loopback without `AddrInUse` races.
use std::{
    io::{self, ErrorKind},
    net::{Ipv4Addr, SocketAddr},
};
use tokio::net::{TcpListener, UdpSocket};

const MAX_ATTEMPTS: usize = 64;

/// Binds a `TcpListener` and a `UdpSocket` on the same OS-assigned port on `127.0.0.1`.
/// Retries with a fresh ephemeral port if the matching UDP port is already occupied.
pub(crate) async fn bind_tcp_udp_pair() -> (TcpListener, UdpSocket, SocketAddr) {
    let mut held_tcp = Vec::new();
    let mut last_err = None;
    for _ in 0..MAX_ATTEMPTS {
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("bind ephemeral loopback TCP listener");
        let addr = tcp.local_addr().expect("read bound TCP address");
        match UdpSocket::bind(addr).await {
            Ok(udp) => return (tcp, udp, addr),
            Err(err) if err.kind() == ErrorKind::AddrInUse => {
                // Keep the TCP listener open across retries so the kernel hands out a new port.
                held_tcp.push(tcp);
                last_err = Some(err);
            }
            Err(err) => panic!("bind loopback UDP socket on {addr}: {err}"),
        }
    }
    panic!(
        "failed to bind matching TCP/UDP loopback port after {MAX_ATTEMPTS} attempts: {:?}",
        last_err
    );
}

async fn bind_pair_from_candidates(
    candidates: impl IntoIterator<Item = SocketAddr>,
) -> io::Result<(TcpListener, UdpSocket, SocketAddr)> {
    let mut last_err = None;
    for addr in candidates {
        let tcp = match TcpListener::bind(addr).await {
            Ok(tcp) => tcp,
            Err(err) if err.kind() == ErrorKind::AddrInUse => {
                last_err = Some(err);
                continue;
            }
            Err(err) => return Err(err),
        };
        let bound = tcp.local_addr()?;
        match UdpSocket::bind(bound).await {
            Ok(udp) => return Ok((tcp, udp, bound)),
            Err(err) if err.kind() == ErrorKind::AddrInUse => {
                drop(tcp);
                last_err = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::new(ErrorKind::AddrInUse, "no candidate addresses")))
}

fn random_loopback_addr(port: u16) -> SocketAddr {
    let [b0, b1, b2, ..] = uuid::Uuid::new_v4().into_bytes();
    let ip = Ipv4Addr::new(127, 1 + (b0 % 254), b1, 1 + (b2 % 254));
    SocketAddr::from((ip, port))
}

/// Binds a `TcpListener` and a `UdpSocket` on the same fixed `port` using a freshly picked
/// loopback IPv4 address in `127.1.0.1..=127.254.255.254`, retrying if that address/port is
/// already occupied on either TCP or UDP.
pub(crate) async fn bind_loopback_pair_on_port(port: u16) -> (TcpListener, UdpSocket, SocketAddr) {
    let candidates = (0..MAX_ATTEMPTS).map(|_| random_loopback_addr(port));
    bind_pair_from_candidates(candidates)
        .await
        .unwrap_or_else(|err| {
            panic!("failed to bind matching TCP/UDP loopback pair on port {port}: {err}")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bind_tcp_udp_pair_returns_matching_loopback_sockets() {
        let (tcp1, udp1, addr1) = bind_tcp_udp_pair().await;
        let (tcp2, udp2, addr2) = bind_tcp_udp_pair().await;
        assert_eq!(tcp1.local_addr().unwrap(), addr1);
        assert_eq!(udp1.local_addr().unwrap(), addr1);
        assert_eq!(tcp2.local_addr().unwrap(), addr2);
        assert_eq!(udp2.local_addr().unwrap(), addr2);
        assert_ne!(addr1.port(), 0);
        assert_ne!(addr1, addr2);
    }

    #[tokio::test]
    async fn bind_loopback_pair_on_port_retries_past_occupied_tcp_and_udp_candidates() {
        let (tcp_blocker, udp_blocker, occupied_both) = bind_loopback_pair_on_port(9100).await;
        assert_eq!(occupied_both.port(), 9100);
        assert!(occupied_both.ip().is_loopback());

        // Pre-occupy only UDP on a candidate address so TCP succeeds and UDP hits AddrInUse.
        let (udp_only, udp_only_addr) = loop {
            let candidate = random_loopback_addr(9100);
            if candidate == occupied_both {
                continue;
            }
            if let Ok(sock) = UdpSocket::bind(candidate).await {
                break (sock, candidate);
            }
        };

        let candidates = [occupied_both, udp_only_addr]
            .into_iter()
            .chain((0..MAX_ATTEMPTS).map(|_| random_loopback_addr(9100)));
        let (tcp, udp, bound) = bind_pair_from_candidates(candidates).await.unwrap();
        assert_ne!(bound, occupied_both);
        assert_ne!(bound, udp_only_addr);
        assert_eq!(tcp.local_addr().unwrap(), bound);
        assert_eq!(udp.local_addr().unwrap(), bound);
        drop((tcp_blocker, udp_blocker, udp_only));
    }
}
