//! Read-only RFC 6762 mDNS `_ipp._tcp.local.` browse helper for Brother VC-500W LAN discovery.
//!
//! Sends one standard PTR query for `_ipp._tcp.local.` to `224.0.0.251:5353` with the unicast
//! response bit set and collects answers within a short bounded window. Zero external crates.
use crate::protocol::brother_vc500w;
use std::{
    collections::{BTreeMap, HashMap},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::Duration,
};
use tokio::{net::UdpSocket, time::Instant};

const MDNS_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const BROWSE_WINDOW: Duration = Duration::from_millis(450);
const MAX_DNS_PACKET_BYTES: usize = 4096;
const MAX_LABEL_JUMPS: usize = 16;

const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_SRV: u16 = 33;

/// One VC-500W mDNS advertisement resolved to an IPv4 address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsVc500wHit {
    pub address: Ipv4Addr,
    pub reported: String,
    pub port: u16,
}

/// Encodes one standard mDNS PTR query for `_ipp._tcp.local.` with QU (unicast-response) bit set.
pub fn build_ipp_ptr_query() -> Vec<u8> {
    let mut pkt = Vec::with_capacity(48);
    // Transaction ID = 0, Flags = 0 (standard query), QDCOUNT = 1, AN/NS/AR = 0.
    pkt.extend_from_slice(&[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in ["_ipp", "_tcp", "local"] {
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    // QTYPE = PTR (12), QCLASS = IN (1) | QU bit (0x8000) -> 0x8001.
    pkt.extend_from_slice(&TYPE_PTR.to_be_bytes());
    pkt.extend_from_slice(&0x8001_u16.to_be_bytes());
    pkt
}

/// Best-effort bounded mDNS browse for Brother VC-500W on the local IPv4 LAN.
/// Never fails the surrounding scan when multicast or UDP sockets are unavailable.
pub async fn browse_vc500w() -> Vec<MdnsVc500wHit> {
    let Ok(socket) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await else {
        return Vec::new();
    };
    let _ = socket.set_multicast_ttl_v4(255);
    let query = build_ipp_ptr_query();
    if socket
        .send_to(&query, SocketAddrV4::new(MDNS_MULTICAST_V4, MDNS_PORT))
        .await
        .is_err()
    {
        return Vec::new();
    }

    let deadline = Instant::now() + BROWSE_WINDOW;
    let mut buf = [0_u8; MAX_DNS_PACKET_BYTES];
    let mut by_ip: BTreeMap<Ipv4Addr, MdnsVc500wHit> = BTreeMap::new();
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        match tokio::time::timeout(remaining, socket.recv_from(&mut buf)).await {
            Ok(Ok((len, SocketAddr::V4(from)))) if len >= 12 => {
                for hit in parse_mdns_vc500w_response(&buf[..len], *from.ip()) {
                    by_ip.entry(hit.address).or_insert(hit);
                }
            }
            Ok(Ok(_)) => continue,
            _ => break,
        }
    }
    by_ip.into_values().collect()
}

/// Parses one raw DNS/mDNS response packet and returns any VC-500W IPv4 hits.
pub fn parse_mdns_vc500w_response(packet: &[u8], source_ip: Ipv4Addr) -> Vec<MdnsVc500wHit> {
    if packet.len() < 12 || packet.len() > MAX_DNS_PACKET_BYTES {
        return Vec::new();
    }
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    // QR bit (0x8000) must be set for responses.
    if flags & 0x8000 == 0 {
        return Vec::new();
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let ancount = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let nscount = u16::from_be_bytes([packet[8], packet[9]]) as usize;
    let arcount = u16::from_be_bytes([packet[10], packet[11]]) as usize;
    let total_rr = ancount.saturating_add(nscount).saturating_add(arcount);
    if qdcount > 64 || total_rr > 128 {
        return Vec::new();
    }

    let mut pos = 12;
    for _ in 0..qdcount {
        let Some((_, next)) = read_dns_name(packet, pos) else {
            return Vec::new();
        };
        if next.checked_add(4).is_none_or(|end| end > packet.len()) {
            return Vec::new();
        }
        pos = next + 4;
    }

    let mut ptr_targets: Vec<String> = Vec::new();
    let mut srv_records: HashMap<String, (u16, String)> = HashMap::new();
    let mut a_records: HashMap<String, Ipv4Addr> = HashMap::new();

    for _ in 0..total_rr {
        let Some((name, after_name)) = read_dns_name(packet, pos) else {
            break;
        };
        if after_name
            .checked_add(10)
            .is_none_or(|end| end > packet.len())
        {
            break;
        }
        let rtype = u16::from_be_bytes([packet[after_name], packet[after_name + 1]]);
        let rdlength =
            u16::from_be_bytes([packet[after_name + 8], packet[after_name + 9]]) as usize;
        let rdata_start = after_name + 10;
        let Some(rdata_end) = rdata_start.checked_add(rdlength) else {
            break;
        };
        if rdata_end > packet.len() {
            break;
        }
        pos = rdata_end;

        match rtype {
            TYPE_PTR if name.eq_ignore_ascii_case(brother_vc500w::VC500W_MDNS_SERVICE) => {
                if let Some((target, _)) = read_dns_name(packet, rdata_start) {
                    ptr_targets.push(target);
                }
            }
            TYPE_SRV if rdlength >= 6 => {
                let port = u16::from_be_bytes([packet[rdata_start + 4], packet[rdata_start + 5]]);
                if let Some((target, _)) = read_dns_name(packet, rdata_start + 6) {
                    srv_records.insert(name.to_ascii_lowercase(), (port, target));
                }
            }
            TYPE_A if rdlength == 4 => {
                let ip = Ipv4Addr::new(
                    packet[rdata_start],
                    packet[rdata_start + 1],
                    packet[rdata_start + 2],
                    packet[rdata_start + 3],
                );
                if !ip.is_unspecified() && !ip.is_multicast() {
                    a_records.insert(name.to_ascii_lowercase(), ip);
                }
            }
            _ => {}
        }
    }

    let mut hits: BTreeMap<Ipv4Addr, MdnsVc500wHit> = BTreeMap::new();
    for instance in &ptr_targets {
        let srv = srv_records.get(&instance.to_ascii_lowercase());
        let host = srv.map(|(_, target)| target.as_str()).unwrap_or("");
        if !brother_vc500w::matches_mdns_name(instance) && !brother_vc500w::matches_mdns_name(host)
        {
            continue;
        }
        let ip = a_records
            .get(&host.to_ascii_lowercase())
            .copied()
            .unwrap_or(source_ip);
        let reported = instance
            .split("._ipp.")
            .next()
            .unwrap_or(instance)
            .trim()
            .to_owned();
        let port = srv.map_or(brother_vc500w::VC500W_TCP_PORT, |(p, _)| *p);
        hits.entry(ip).or_insert(MdnsVc500wHit {
            address: ip,
            reported: if reported.is_empty() {
                brother_vc500w::VC_500W.display_name.to_owned()
            } else {
                reported
            },
            port,
        });
    }
    // Also match SRV-only or A-only responses when the host itself carries "vc-500w".
    for (host_lower, &ip) in &a_records {
        if brother_vc500w::matches_mdns_name(host_lower) {
            hits.entry(ip).or_insert(MdnsVc500wHit {
                address: ip,
                reported: brother_vc500w::VC_500W.display_name.to_owned(),
                port: brother_vc500w::VC500W_TCP_PORT,
            });
        }
    }

    hits.into_values().collect()
}

fn read_dns_name(packet: &[u8], start: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut cursor = start;
    let mut next_after_name = None;
    let mut jumps = 0;

    loop {
        let len = *packet.get(cursor)?;
        if len == 0 {
            let end = next_after_name.unwrap_or(cursor + 1);
            return Some((
                if labels.is_empty() {
                    String::new()
                } else {
                    format!("{}.", labels.join("."))
                },
                end,
            ));
        }
        if len & 0xC0 == 0xC0 {
            let lo = *packet.get(cursor + 1)?;
            let offset = (usize::from(len & 0x3F) << 8) | usize::from(lo);
            if offset >= packet.len() || jumps >= MAX_LABEL_JUMPS {
                return None;
            }
            if next_after_name.is_none() {
                next_after_name = Some(cursor + 2);
            }
            cursor = offset;
            jumps += 1;
            continue;
        }
        if len & 0xC0 != 0 {
            return None;
        }
        let l = usize::from(len);
        let label_start = cursor + 1;
        let label_end = label_start.checked_add(l)?;
        let bytes = packet.get(label_start..label_end)?;
        labels.push(String::from_utf8_lossy(bytes).into_owned());
        cursor = label_end;
        if labels.len() > 64 {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_name(buf: &mut Vec<u8>, name: &str) {
        for label in name.trim_end_matches('.').split('.') {
            buf.push(label.len() as u8);
            buf.extend_from_slice(label.as_bytes());
        }
        buf.push(0);
    }

    #[test]
    fn parses_vc500w_mdns_ptr_srv_and_a_records() {
        let mut pkt = vec![0, 0, 0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 2];
        // Answer: PTR _ipp._tcp.local. -> Brother VC-500W A1B2._ipp._tcp.local.
        let service_offset = pkt.len();
        push_name(&mut pkt, "_ipp._tcp.local.");
        pkt.extend_from_slice(&TYPE_PTR.to_be_bytes());
        pkt.extend_from_slice(&1_u16.to_be_bytes());
        pkt.extend_from_slice(&120_u32.to_be_bytes());
        let mut ptr_rdata = Vec::new();
        ptr_rdata.push(20);
        ptr_rdata.extend_from_slice(b"Brother VC-500W A1B2");
        ptr_rdata.extend_from_slice(&[0xC0, service_offset as u8]);
        pkt.extend_from_slice(&(ptr_rdata.len() as u16).to_be_bytes());
        let instance_offset = pkt.len();
        pkt.extend_from_slice(&ptr_rdata);

        // Additional 1: SRV -> vc500w-a1b2.local.:631
        pkt.extend_from_slice(&[0xC0, instance_offset as u8]);
        pkt.extend_from_slice(&TYPE_SRV.to_be_bytes());
        pkt.extend_from_slice(&1_u16.to_be_bytes());
        pkt.extend_from_slice(&120_u32.to_be_bytes());
        let mut srv_rdata = vec![0, 0, 0, 0, 0x02, 0x77]; // port 631
        push_name(&mut srv_rdata, "vc-500w-a1b2.local.");
        pkt.extend_from_slice(&(srv_rdata.len() as u16).to_be_bytes());
        pkt.extend_from_slice(&srv_rdata);

        // Additional 2: A vc-500w-a1b2.local. -> 192.0.2.55
        push_name(&mut pkt, "vc-500w-a1b2.local.");
        pkt.extend_from_slice(&TYPE_A.to_be_bytes());
        pkt.extend_from_slice(&1_u16.to_be_bytes());
        pkt.extend_from_slice(&120_u32.to_be_bytes());
        pkt.extend_from_slice(&4_u16.to_be_bytes());
        pkt.extend_from_slice(&[192, 0, 2, 55]);

        let hits = parse_mdns_vc500w_response(&pkt, Ipv4Addr::new(192, 0, 2, 1));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].address, Ipv4Addr::new(192, 0, 2, 55));
        assert_eq!(hits[0].reported, "Brother VC-500W A1B2");
    }

    #[test]
    fn ignores_non_vc500w_printers_and_pointer_loops() {
        let mut other = vec![0, 0, 0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 0];
        push_name(&mut other, "_ipp._tcp.local.");
        other.extend_from_slice(&TYPE_PTR.to_be_bytes());
        other.extend_from_slice(&1_u16.to_be_bytes());
        other.extend_from_slice(&120_u32.to_be_bytes());
        let mut rdata = Vec::new();
        push_name(&mut rdata, "Office Laser._ipp._tcp.local.");
        other.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        other.extend_from_slice(&rdata);
        assert!(parse_mdns_vc500w_response(&other, Ipv4Addr::new(192, 0, 2, 9)).is_empty());

        // Malicious self-referential pointer loop at offset 12.
        let loop_pkt = [0, 0, 0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 0, 0xC0, 0x0C];
        assert!(parse_mdns_vc500w_response(&loop_pkt, Ipv4Addr::new(192, 0, 2, 9)).is_empty());
    }
}
