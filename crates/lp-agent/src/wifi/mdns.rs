//! Minimal single-shot NIC-bound mDNS (`224.0.0.251:5353`) discovery for `_pdl-datastream._tcp.local.`.
//!
//! Used exclusively as a fallback to locate a printer's IPv4 address on a Wi-Fi Direct SoftAP
//! subnet when neither DHCP server identifier nor gateway IP is available (notably Epson Simple AP
//! deployments on OS builds where DHCP option 54 is absent). Never runs a persistent background
//! mDNS daemon and never touches the primary uplink NIC.

use crate::wifi::{WifiLease, net_socket::bind_mdns_udp_bound, permit::WifiPermitLease};
use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::Duration,
};
use tokio::time::{Instant, timeout};

/// Multicast IPv4 group for mDNS (RFC 6762).
pub const MDNS_MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
/// Standard mDNS UDP port.
pub const MDNS_PORT: u16 = 5353;
/// DNS-SD service name for raw TCP 9100 printers.
pub const PDL_DATASTREAM_SERVICE: &str = "_pdl-datastream._tcp.local";

const DNS_TYPE_A: u16 = 1;
const DNS_TYPE_PTR: u16 = 12;
const DNS_CLASS_IN: u16 = 1;
/// RFC 6762 §5.4 unicast-response bit (QU) so responders may reply directly to our ephemeral port.
const DNS_CLASS_IN_QU: u16 = 0x8001;
const MAX_COMPRESSION_JUMPS: usize = 16;

/// Encodes a minimal DNS-SD PTR query for `service_name` (for example `_pdl-datastream._tcp.local`)
/// with the RFC 6762 QU (unicast response) bit set.
pub fn encode_mdns_ptr_query(service_name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    // Header: ID=0, Flags=0 (standard query), QDCOUNT=1, AN/NS/AR=0.
    out.extend_from_slice(&[
        0x00, 0x00, // ID
        0x00, 0x00, // Flags
        0x00, 0x01, // QDCOUNT = 1
        0x00, 0x00, // ANCOUNT
        0x00, 0x00, // NSCOUNT
        0x00, 0x00, // ARCOUNT
    ]);
    for label in service_name.trim_end_matches('.').split('.') {
        let bytes = label.as_bytes();
        if !bytes.is_empty() && bytes.len() <= 63 {
            out.push(bytes.len() as u8);
            out.extend_from_slice(bytes);
        }
    }
    out.push(0x00); // root label
    out.extend_from_slice(&DNS_TYPE_PTR.to_be_bytes());
    out.extend_from_slice(&DNS_CLASS_IN_QU.to_be_bytes());
    out
}

/// Parses an mDNS response packet and returns all valid IPv4 `A` record addresses found in the
/// Answer or Additional sections.
pub fn parse_mdns_response_ipv4s(packet: &[u8]) -> Vec<Ipv4Addr> {
    if packet.len() < 12 {
        return Vec::new();
    }
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    // QR bit (0x8000) must be set for responses, and RCODE (low 4 bits) must be 0.
    if (flags & 0x8000) == 0 || (flags & 0x000F) != 0 {
        return Vec::new();
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    let ancount = u16::from_be_bytes([packet[6], packet[7]]);
    let nscount = u16::from_be_bytes([packet[8], packet[9]]);
    let arcount = u16::from_be_bytes([packet[10], packet[11]]);

    let mut offset = 12usize;
    for _ in 0..qdcount {
        let Some(next) = skip_dns_name(packet, offset) else {
            return Vec::new();
        };
        offset = next.saturating_add(4); // QTYPE + QCLASS
        if offset > packet.len() {
            return Vec::new();
        }
    }

    let mut out = Vec::new();
    let total_rr = usize::from(ancount) + usize::from(nscount) + usize::from(arcount);
    for rr_idx in 0..total_rr {
        let Some(after_name) = skip_dns_name(packet, offset) else {
            break;
        };
        if after_name + 10 > packet.len() {
            break;
        }
        let rtype = u16::from_be_bytes([packet[after_name], packet[after_name + 1]]);
        let rclass = u16::from_be_bytes([packet[after_name + 2], packet[after_name + 3]]) & 0x7FFF;
        let rdlength = usize::from(u16::from_be_bytes([
            packet[after_name + 8],
            packet[after_name + 9],
        ]));
        let rdata_start = after_name + 10;
        let Some(rdata_end) = rdata_start.checked_add(rdlength) else {
            break;
        };
        if rdata_end > packet.len() {
            break;
        }

        let in_authority =
            rr_idx >= usize::from(ancount) && rr_idx < usize::from(ancount) + usize::from(nscount);
        if !in_authority && rtype == DNS_TYPE_A && rclass == DNS_CLASS_IN && rdlength == 4 {
            let ip = Ipv4Addr::new(
                packet[rdata_start],
                packet[rdata_start + 1],
                packet[rdata_start + 2],
                packet[rdata_start + 3],
            );
            if !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_broadcast()
                && !out.contains(&ip)
            {
                out.push(ip);
            }
        }
        offset = rdata_end;
    }
    out
}

fn skip_dns_name(packet: &[u8], mut offset: usize) -> Option<usize> {
    let mut jumps = 0usize;
    let mut end_offset = None;
    loop {
        let &len = packet.get(offset)?;
        if len == 0 {
            return Some(end_offset.unwrap_or(offset + 1));
        }
        if (len & 0xC0) == 0xC0 {
            let low = *packet.get(offset + 1)?;
            let ptr = usize::from(u16::from_be_bytes([len & 0x3F, low]));
            if end_offset.is_none() {
                end_offset = Some(offset + 2);
            }
            jumps += 1;
            if jumps > MAX_COMPRESSION_JUMPS || ptr >= packet.len() {
                return None;
            }
            offset = ptr;
            continue;
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        offset = offset.checked_add(1 + usize::from(len))?;
        if offset > packet.len() {
            return None;
        }
    }
}

/// Sends a single-shot NIC-bound mDNS PTR query for `_pdl-datastream._tcp.local.` on `lease`'s
/// secondary Wi-Fi adapter and returns the first printer IPv4 address answered within `wait`.
///
/// Prioritizes IPv4 addresses belonging to `lease.local_cidr()` and excludes `lease.local_ip`
/// itself so the host never dials itself.
pub async fn discover_printer_ip_via_mdns(
    lease: &WifiLease,
    wait: Duration,
    permit: &WifiPermitLease,
) -> Option<Ipv4Addr> {
    permit.check().ok()?;
    let socket = bind_mdns_udp_bound(lease, permit).ok()?;
    let target = SocketAddr::V4(SocketAddrV4::new(MDNS_MULTICAST_ADDR, MDNS_PORT));
    let query = encode_mdns_ptr_query(PDL_DATASTREAM_SERVICE);
    tokio::select! {
        biased;
        _ = permit.wait_revoked() => return None,
        res = socket.send_to(&query, target) => { res.ok()?; }
    }

    let lease_cidr = lease.local_cidr();
    let deadline = Instant::now() + wait.max(Duration::from_millis(100));
    let mut fallback: Option<Ipv4Addr> = None;
    let mut buf = [0u8; 2048];

    loop {
        if permit.is_revoked() {
            return None;
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return fallback;
        };
        if remaining.is_zero() {
            return fallback;
        }
        let recv = tokio::select! {
            biased;
            _ = permit.wait_revoked() => return None,
            res = timeout(remaining, socket.recv_from(&mut buf)) => res,
        };
        match recv {
            Ok(Ok((size, from))) => {
                if permit.is_revoked() {
                    return None;
                }
                let candidates = parse_mdns_response_ipv4s(&buf[..size]);
                for ip in candidates {
                    if ip == lease.local_ip || ip.is_loopback() {
                        continue;
                    }
                    if lease_cidr.contains(ip) {
                        return Some(ip);
                    }
                    if fallback.is_none() {
                        fallback = Some(ip);
                    }
                }
                if fallback.is_none()
                    && let SocketAddr::V4(v4) = from
                {
                    let peer = *v4.ip();
                    if peer != lease.local_ip && !peer.is_loopback() && lease_cidr.contains(peer) {
                        fallback = Some(peer);
                    }
                }
            }
            Ok(Err(_)) | Err(_) => return fallback,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_pdl_datastream_ptr_query() {
        let q = encode_mdns_ptr_query(PDL_DATASTREAM_SERVICE);
        assert_eq!(&q[4..6], &[0x00, 0x01]); // QDCOUNT = 1
        assert!(q.windows(15).any(|w| w == b"_pdl-datastream"));
        assert!(q.windows(4).any(|w| w == b"_tcp"));
        assert!(q.windows(5).any(|w| w == b"local"));
        assert_eq!(&q[q.len() - 4..], &[0x00, 0x0C, 0x80, 0x01]);
    }

    #[test]
    fn parses_compressed_mdns_response_and_guards_pointer_loops() {
        let mut resp = vec![
            0x00, 0x00, // ID
            0x84, 0x00, // QR=1, AA=1
            0x00, 0x00, // QDCOUNT=0
            0x00, 0x01, // ANCOUNT=1 (PTR)
            0x00, 0x00, // NSCOUNT=0
            0x00, 0x01, // ARCOUNT=1 (A)
        ];
        // Answer: `_pdl-datastream._tcp.local.` PTR -> `printer.local.`
        resp.extend_from_slice(&[
            15, b'_', b'p', b'd', b'l', b'-', b'd', b'a', b't', b'a', b's', b't', b'r', b'e', b'a',
            b'm', 4, b'_', b't', b'c', b'p', 5, b'l', b'o', b'c', b'a', b'l', 0,
        ]);
        resp.extend_from_slice(&DNS_TYPE_PTR.to_be_bytes());
        resp.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
        resp.extend_from_slice(&120_u32.to_be_bytes());
        let ptr_rdata = [7, b'p', b'r', b'i', b'n', b't', b'e', b'r', 0xC0, 33]; // pointer to `local`
        resp.extend_from_slice(&(ptr_rdata.len() as u16).to_be_bytes());
        resp.extend_from_slice(&ptr_rdata);

        // Additional: `printer.local.` A -> `198.51.100.1`
        resp.extend_from_slice(&[7, b'p', b'r', b'i', b'n', b't', b'e', b'r', 0xC0, 33]);
        resp.extend_from_slice(&DNS_TYPE_A.to_be_bytes());
        resp.extend_from_slice(&0x8001_u16.to_be_bytes()); // cache-flush bit set
        resp.extend_from_slice(&120_u32.to_be_bytes());
        resp.extend_from_slice(&4_u16.to_be_bytes());
        resp.extend_from_slice(&[198, 51, 100, 1]);

        assert_eq!(
            parse_mdns_response_ipv4s(&resp),
            vec![Ipv4Addr::new(198, 51, 100, 1)]
        );

        // Self-referential DNS compression pointer loop must return cleanly without hanging.
        let bad_loop = [
            0x00, 0x00, 0x84, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x0C,
        ];
        assert!(parse_mdns_response_ipv4s(&bad_loop).is_empty());
    }
}
