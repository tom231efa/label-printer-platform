//! Minimal read-only SNMPv1 GET client supporting multi-byte BER lengths (`0x81` / `0x82`) for
//! Brother QL2 (`ql2-bson`) media-chip responses (154-byte BSON OCTET STRING over UDP 161).
use crate::protocol::snmp;
use anyhow::{Context, Result, bail, ensure};
use std::net::SocketAddr;
use tokio::{net::UdpSocket, time::timeout};

const SNMP_COMMUNITY: &[u8] = b"public";
const SNMP_GET_PDU: u8 = 0xA0;
const SNMP_GET_RESPONSE_PDU: u8 = 0xA2;
const SNMP_MAX_PACKET_BYTES: usize = 2_048;

fn ber_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let len = body.len();
    let mut out = Vec::with_capacity(len + 4);
    out.push(tag);
    if len < 0x80 {
        out.push(len as u8);
    } else if len <= 0xFF {
        out.push(0x81);
        out.push(len as u8);
    } else {
        debug_assert!(len <= u16::MAX as usize);
        out.push(0x82);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    }
    out.extend_from_slice(body);
    out
}

fn ber_integer(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let start = bytes
        .iter()
        .position(|&b| b != 0)
        .unwrap_or(bytes.len() - 1);
    let mut body = Vec::with_capacity(5);
    if bytes[start] & 0x80 != 0 {
        body.push(0);
    }
    body.extend_from_slice(&bytes[start..]);
    ber_tlv(0x02, &body)
}

fn ber_oid_arcs(oid: &[u32]) -> Vec<u8> {
    let mut body = vec![(oid[0] * 40 + oid[1]) as u8];
    for &arc in &oid[2..] {
        let mut groups = vec![(arc & 0x7F) as u8];
        let mut rest = arc >> 7;
        while rest != 0 {
            groups.push(0x80 | (rest & 0x7F) as u8);
            rest >>= 7;
        }
        body.extend(groups.iter().rev());
    }
    body
}

fn build_snmp_get_request(id: u32, oid: &[u32]) -> Vec<u8> {
    let binding = ber_tlv(
        0x30,
        &[ber_tlv(0x06, &ber_oid_arcs(oid)), ber_tlv(0x05, &[])].concat(),
    );
    let pdu = ber_tlv(
        SNMP_GET_PDU,
        &[
            ber_integer(id),
            ber_integer(0),
            ber_integer(0),
            ber_tlv(0x30, &binding),
        ]
        .concat(),
    );
    ber_tlv(
        0x30,
        &[ber_integer(0), ber_tlv(0x04, SNMP_COMMUNITY), pdu].concat(),
    )
}

fn ber_element(data: &[u8], tag: u8) -> Result<(&[u8], &[u8])> {
    ensure!(data.len() >= 2 && data[0] == tag, "耗材数据响应异常");
    let (length, header) = match data[1] {
        n if n < 0x80 => (usize::from(n), 2),
        0x81 => (usize::from(*data.get(2).context("耗材数据响应异常")?), 3),
        0x82 => {
            let hi = *data.get(2).context("耗材数据响应异常")?;
            let lo = *data.get(3).context("耗材数据响应异常")?;
            (usize::from(u16::from_be_bytes([hi, lo])), 4)
        }
        _ => bail!("耗材数据响应异常"),
    };
    ensure!(data.len() >= header + length, "耗材数据响应不完整");
    Ok((&data[header..header + length], &data[header + length..]))
}

fn ber_whole_element(data: &[u8], tag: u8) -> Result<&[u8]> {
    let (body, rest) = ber_element(data, tag)?;
    ensure!(rest.is_empty(), "耗材数据响应异常");
    Ok(body)
}

fn ber_unsigned(body: &[u8]) -> Result<u32> {
    ensure!(
        !body.is_empty() && body.len() <= 5 && body[0] & 0x80 == 0,
        "耗材数据响应异常"
    );
    let value = body.iter().fold(0_u64, |acc, &b| (acc << 8) | u64::from(b));
    u32::try_from(value).context("耗材数据响应异常")
}

fn parse_snmp_bytes_response(packet: &[u8], id: u32, expected_oid: &[u32]) -> Result<Vec<u8>> {
    let message = ber_whole_element(packet, 0x30)?;
    let (version, rest) = ber_element(message, 0x02)?;
    let (community, rest) = ber_element(rest, 0x04)?;
    ensure!(
        ber_unsigned(version)? == 0 && community == SNMP_COMMUNITY,
        "耗材数据响应不匹配"
    );
    let pdu = ber_whole_element(rest, SNMP_GET_RESPONSE_PDU)?;
    let (request_id, rest) = ber_element(pdu, 0x02)?;
    ensure!(ber_unsigned(request_id)? == id, "耗材数据响应不匹配");
    let (error_status, rest) = ber_element(rest, 0x02)?;
    ensure!(ber_unsigned(error_status)? == 0, "设备不支持耗材查询");
    let (error_index, rest) = ber_element(rest, 0x02)?;
    ensure!(ber_unsigned(error_index)? == 0, "耗材数据响应异常");
    let bindings = ber_whole_element(rest, 0x30)?;
    let binding = ber_whole_element(bindings, 0x30)?;
    let (name, rest) = ber_element(binding, 0x06)?;
    ensure!(name == ber_oid_arcs(expected_oid), "耗材数据响应不匹配");
    Ok(ber_whole_element(rest, 0x04)?.to_vec())
}

/// Issues a read-only SNMPv1 GET expecting an OCTET STRING reply (supporting `0x81` / `0x82`
/// BER lengths up to 2 KiB).
pub(super) async fn snmp_get_long_bytes(
    target: SocketAddr,
    oid: &[u32],
    patience: snmp::Patience,
) -> Result<Vec<u8>> {
    let local: SocketAddr = if target.is_ipv4() {
        "0.0.0.0:0".parse()?
    } else {
        "[::]:0".parse()?
    };
    let socket = UdpSocket::bind(local).await?;
    socket.connect(target).await?;
    for _ in 0..patience.attempts {
        let id = uuid::Uuid::new_v4().as_fields().0 & 0x7FFF_FFFF;
        socket.send(&build_snmp_get_request(id, oid)).await?;
        let mut packet = [0_u8; SNMP_MAX_PACKET_BYTES];
        match timeout(patience.wait, socket.recv(&mut packet)).await {
            Ok(Ok(size)) => return parse_snmp_bytes_response(&packet[..size], id, oid),
            Ok(Err(error)) => return Err(error).context("无法连接设备"),
            Err(_) => {}
        }
    }
    bail!("查询耗材信息超时")
}

#[cfg(test)]
pub(crate) fn build_snmp_test_reply(
    request: &[u8],
    oid_override: Option<&[u32]>,
    payload: &[u8],
) -> Vec<u8> {
    let (message, _) = ber_element(request, 0x30).unwrap();
    let (_, rest) = ber_element(message, 0x02).unwrap();
    let (_, rest) = ber_element(rest, 0x04).unwrap();
    let (pdu, _) = ber_element(rest, rest[0]).unwrap();
    let (id, rest) = ber_element(pdu, 0x02).unwrap();
    let (_, rest) = ber_element(rest, 0x02).unwrap();
    let (_, rest) = ber_element(rest, 0x02).unwrap();
    let (bindings, _) = ber_element(rest, 0x30).unwrap();
    let (binding, _) = ber_element(bindings, 0x30).unwrap();
    let (asked, _) = ber_element(binding, 0x06).unwrap();
    let oid_bytes = oid_override.map_or_else(|| asked.to_vec(), ber_oid_arcs);
    let binding = ber_tlv(
        0x30,
        &[ber_tlv(0x06, &oid_bytes), ber_tlv(0x04, payload)].concat(),
    );
    let pdu = ber_tlv(
        SNMP_GET_RESPONSE_PDU,
        &[
            ber_tlv(0x02, id),
            ber_integer(0),
            ber_integer(0),
            ber_tlv(0x30, &binding),
        ]
        .concat(),
    );
    ber_tlv(
        0x30,
        &[ber_integer(0), ber_tlv(0x04, SNMP_COMMUNITY), pdu].concat(),
    )
}

#[cfg(test)]
pub(crate) fn requested_snmp_oid(request: &[u8]) -> Vec<u8> {
    let (message, _) = ber_element(request, 0x30).unwrap();
    let (_, rest) = ber_element(message, 0x02).unwrap();
    let (_, rest) = ber_element(rest, 0x04).unwrap();
    let (pdu, _) = ber_element(rest, rest[0]).unwrap();
    let (_, rest) = ber_element(pdu, 0x02).unwrap();
    let (_, rest) = ber_element(rest, 0x02).unwrap();
    let (_, rest) = ber_element(rest, 0x02).unwrap();
    let (bindings, _) = ber_element(rest, 0x30).unwrap();
    let (binding, _) = ber_element(bindings, 0x30).unwrap();
    let (asked, _) = ber_element(binding, 0x06).unwrap();
    asked.to_vec()
}

#[cfg(test)]
pub(crate) fn encode_oid_arcs_for_test(oid: &[u32]) -> Vec<u8> {
    ber_oid_arcs(oid)
}
