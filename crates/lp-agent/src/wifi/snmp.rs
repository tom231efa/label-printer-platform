//! Minimal read-only SNMPv1 client bound to a secondary Wi-Fi NIC for Brother Wi-Fi Direct
//! status polling, hardware serial retrieval, and QL2 154-byte BSON media-chip reading.
//!
//! Wire format matches the platform's `src/protocol/snmp.rs` and `src/protocol/brother_ql2_snmp.rs`
//! byte-for-byte, supporting single-byte and multi-byte (`0x81` / `0x82`) BER lengths up to 2 KiB
//! with community `"public"` and zero write PDUs.

use crate::wifi::{
    WifiLease,
    net_socket::{bind_udp_bound, resolve_snmp_port},
    permit::WifiPermitLease,
};
use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::{QL2_DC1_CMD1, QL2_DC1_CMD2, QL2_DC1_RESULT_OK};
use std::{net::Ipv4Addr, time::Duration};
use tokio::time::{Instant, timeout};

/// Standard SNMP UDP port.
pub const SNMP_DEFAULT_PORT: u16 = 161;
/// ASN.1 BER tag for SNMPv1 GetRequest-PDU.
pub const SNMP_PDU_GET: u8 = 0xA0;
/// ASN.1 BER tag for SNMPv1 GetNextRequest-PDU.
pub const SNMP_PDU_GET_NEXT: u8 = 0xA1;
const SNMP_PDU_GET_RESPONSE: u8 = 0xA2;
const SNMP_COMMUNITY: &[u8] = b"public";
const SNMP_MAX_PACKET_BYTES: usize = 2_048;

/// Brother enterprise SNMP OID returning the raw 32-byte raster status block in any command mode.
pub const BROTHER_STATUS_OID: [u32; 14] = [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 6, 1, 0];
/// Brother enterprise SNMP OID returning the full hardware serial number matching USB descriptors.
pub const BROTHER_SERIAL_OID: [u32; 17] = [1, 3, 6, 1, 4, 1, 2435, 2, 3, 9, 4, 2, 1, 5, 5, 1, 0];
/// Brother QL2 SNMP OID returning the raw 154-byte BSON media-chip document (without DC1 header).
pub const BROTHER_QL2_MEDIA_CHIP_OID: [u32; 17] =
    [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 8, 1, 50, 1, 2, 1];
/// Host-Resources MIB `hrDeviceDescr.1` OID.
pub const HR_DEVICE_DESCR_OID: [u32; 12] = [1, 3, 6, 1, 2, 1, 25, 3, 2, 1, 3, 1];
/// Printer-MIB `prtGeneralSerialNumber.1` fallback OID.
pub const PRT_GENERAL_SERIAL_OID: [u32; 12] = [1, 3, 6, 1, 2, 1, 43, 5, 1, 1, 17, 1];

/// Retry budget for one SNMPv1 query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnmpPatience {
    pub attempts: usize,
    pub wait: Duration,
}

impl SnmpPatience {
    /// Used when print progress depends on SNMP: retries one lost UDP datagram.
    pub const FIRM: Self = Self {
        attempts: 2,
        wait: Duration::from_millis(1_500),
    };
    /// Used for optional metadata (serial, model description) or quick SNMP availability probe.
    pub const BRIEF: Self = Self {
        attempts: 1,
        wait: Duration::from_millis(700),
    };

    pub fn from_timeout_ms(timeout_ms: u64, attempts: usize) -> Self {
        Self {
            attempts: attempts.max(1),
            wait: Duration::from_millis(timeout_ms.max(100)),
        }
    }
}

/// Decoded SNMPv1 variable binding value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnmpValue {
    Integer(u32),
    Bytes(Vec<u8>),
}

/// Encodes one ASN.1 BER TLV supporting short (`< 0x80`), `0x81`, and `0x82` lengths.
pub fn ber_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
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

/// Encodes a non-negative `u32` as an ASN.1 BER INTEGER.
pub fn ber_integer(value: u32) -> Vec<u8> {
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

/// Encodes an OID's value octets (without tag `0x06` or length).
pub fn encode_oid_arcs(oid: &[u32]) -> Vec<u8> {
    if oid.len() < 2 {
        return Vec::new();
    }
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

/// Encodes an SNMPv1 GetRequest (`0xA0`) or GetNextRequest (`0xA1`) packet for one OID.
pub fn encode_snmp_request(pdu_tag: u8, request_id: u32, oid: &[u32]) -> Vec<u8> {
    let binding = ber_tlv(
        0x30,
        &[ber_tlv(0x06, &encode_oid_arcs(oid)), ber_tlv(0x05, &[])].concat(),
    );
    let pdu = ber_tlv(
        pdu_tag,
        &[
            ber_integer(request_id),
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
    ensure!(data.len() >= 2 && data[0] == tag, "设备状态响应异常");
    let (length, header) = match data[1] {
        n if n < 0x80 => (usize::from(n), 2),
        0x81 => (usize::from(*data.get(2).context("设备状态响应异常")?), 3),
        0x82 => {
            let hi = *data.get(2).context("设备状态响应异常")?;
            let lo = *data.get(3).context("设备状态响应异常")?;
            (usize::from(u16::from_be_bytes([hi, lo])), 4)
        }
        _ => bail!("设备状态响应异常"),
    };
    ensure!(data.len() >= header + length, "设备状态响应不完整");
    Ok((&data[header..header + length], &data[header + length..]))
}

fn ber_whole_element(data: &[u8], tag: u8) -> Result<&[u8]> {
    let (body, rest) = ber_element(data, tag)?;
    ensure!(rest.is_empty(), "设备状态响应异常");
    Ok(body)
}

fn ber_unsigned(body: &[u8]) -> Result<u32> {
    ensure!(
        !body.is_empty() && body.len() <= 5 && body[0] & 0x80 == 0,
        "设备状态响应异常"
    );
    let value = body.iter().fold(0_u64, |acc, &b| (acc << 8) | u64::from(b));
    u32::try_from(value).context("设备状态响应异常")
}

fn decode_snmp_pdu_body(rest: &[u8]) -> Result<(Vec<u8>, SnmpValue)> {
    let (error_status, rest) = ber_element(rest, 0x02)?;
    ensure!(ber_unsigned(error_status)? == 0, "设备不支持状态查询");
    let (error_index, rest) = ber_element(rest, 0x02)?;
    ensure!(ber_unsigned(error_index)? == 0, "设备状态响应异常");
    let bindings = ber_whole_element(rest, 0x30)?;
    let binding = ber_whole_element(bindings, 0x30)?;
    let (name, rest) = ber_element(binding, 0x06)?;
    let value = match rest.first() {
        Some(0x02) => SnmpValue::Integer(ber_unsigned(ber_whole_element(rest, 0x02)?)?),
        Some(0x04) => SnmpValue::Bytes(ber_whole_element(rest, 0x04)?.to_vec()),
        _ => bail!("设备状态响应异常"),
    };
    Ok((name.to_vec(), value))
}

/// Validates and decodes an error-free SNMPv1 GetResponse packet matching any `request_id` in
/// `expected_ids`.
///
/// Returns `Ok(None)` when the datagram is malformed or belongs to an unrecognized `request_id`
/// (allowing the caller to ignore stray packets while waiting within its timeout budget),
/// `Ok(Some((encoded_oid_arcs, value)))` on a matching error-free reply, and `Err(_)` when a
/// matching reply carries an SNMP error status or malformed varbind payload.
fn decode_snmp_response_for_ids(
    packet: &[u8],
    expected_ids: &[u32],
) -> Result<Option<(Vec<u8>, SnmpValue)>> {
    let Ok(message) = ber_whole_element(packet, 0x30) else {
        return Ok(None);
    };
    let Ok((version, rest)) = ber_element(message, 0x02) else {
        return Ok(None);
    };
    let Ok((community, rest)) = ber_element(rest, 0x04) else {
        return Ok(None);
    };
    if ber_unsigned(version).ok() != Some(0) || community != SNMP_COMMUNITY {
        return Ok(None);
    }
    let Ok(pdu) = ber_whole_element(rest, SNMP_PDU_GET_RESPONSE) else {
        return Ok(None);
    };
    let Ok((request_id, rest)) = ber_element(pdu, 0x02) else {
        return Ok(None);
    };
    let Ok(resp_id) = ber_unsigned(request_id) else {
        return Ok(None);
    };
    if !expected_ids.contains(&resp_id) {
        return Ok(None);
    }
    decode_snmp_pdu_body(rest).map(Some)
}

/// Validates and decodes an error-free SNMPv1 GetResponse packet matching `expected_id`.
/// Returns `(encoded_oid_arcs, value)`.
pub fn decode_snmp_response(packet: &[u8], expected_id: u32) -> Result<(Vec<u8>, SnmpValue)> {
    let message = ber_whole_element(packet, 0x30)?;
    let (version, rest) = ber_element(message, 0x02)?;
    let (community, rest) = ber_element(rest, 0x04)?;
    ensure!(
        ber_unsigned(version)? == 0 && community == SNMP_COMMUNITY,
        "设备状态响应不匹配"
    );
    let pdu = ber_whole_element(rest, SNMP_PDU_GET_RESPONSE)?;
    let (request_id, rest) = ber_element(pdu, 0x02)?;
    ensure!(
        ber_unsigned(request_id)? == expected_id,
        "设备状态响应不匹配"
    );
    decode_snmp_pdu_body(rest)
}

async fn exchange_bound(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    pdu_tag: u8,
    oid: &[u32],
    patience: SnmpPatience,
    permit: &WifiPermitLease,
) -> Result<(Vec<u8>, SnmpValue)> {
    permit.check().map_err(|e| anyhow::anyhow!("{e}"))?;
    let port = resolve_snmp_port(lease);
    let socket = bind_udp_bound(lease, target_ip, port, permit)
        .await
        .context("绑定无线直连网卡发送 SNMP 失败")?;
    let attempts = patience.attempts.max(1);
    let mut sent_ids = Vec::with_capacity(attempts);
    for _ in 0..attempts {
        permit.check().map_err(|e| anyhow::anyhow!("{e}"))?;
        let id = uuid::Uuid::new_v4().as_fields().0 & 0x7FFF_FFFF;
        sent_ids.push(id);
        let req = encode_snmp_request(pdu_tag, id, oid);
        tokio::select! {
            biased;
            err = permit.wait_revoked() => bail!("{err}"),
            res = socket.send(&req) => {
                res.context("发送状态查询失败")?;
            }
        }
        let attempt_deadline = Instant::now() + patience.wait;
        while let Some(remaining) = attempt_deadline.checked_duration_since(Instant::now()) {
            permit.check().map_err(|e| anyhow::anyhow!("{e}"))?;
            if remaining.is_zero() {
                break;
            }
            let mut packet = [0u8; SNMP_MAX_PACKET_BYTES];
            let recv = tokio::select! {
                biased;
                err = permit.wait_revoked() => bail!("{err}"),
                res = timeout(remaining, socket.recv(&mut packet)) => res,
            };
            match recv {
                Ok(Ok(size)) => {
                    permit.check().map_err(|e| anyhow::anyhow!("{e}"))?;
                    match decode_snmp_response_for_ids(&packet[..size], &sent_ids)? {
                        Some(decoded) => return Ok(decoded),
                        None => continue,
                    }
                }
                Ok(Err(err)) => return Err(err).context("无法连接设备"),
                Err(_) => break,
            }
        }
    }
    bail!("查询设备状态超时")
}

/// Issues a NIC-bound read-only SNMPv1 GET for `oid`, gated by `permit`.
pub async fn snmp_get_bound(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    oid: &[u32],
    patience: SnmpPatience,
    permit: &WifiPermitLease,
) -> Result<SnmpValue> {
    let (name, value) =
        exchange_bound(lease, target_ip, SNMP_PDU_GET, oid, patience, permit).await?;
    ensure!(name == encode_oid_arcs(oid), "设备状态响应不匹配");
    Ok(value)
}

/// Issues a NIC-bound read-only SNMPv1 GETNEXT below `column` and returns `(index_arcs, value)`.
pub async fn snmp_get_next_bound(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    column: &[u32],
    patience: SnmpPatience,
    permit: &WifiPermitLease,
) -> Result<(Vec<u32>, SnmpValue)> {
    let (name, value) = exchange_bound(
        lease,
        target_ip,
        SNMP_PDU_GET_NEXT,
        column,
        patience,
        permit,
    )
    .await?;
    let prefix = encode_oid_arcs(column);
    ensure!(
        name.len() > prefix.len() && name.starts_with(&prefix),
        "设备不支持状态查询"
    );
    ensure!(
        name.last().is_some_and(|b| b & 0x80 == 0),
        "设备状态响应异常"
    );
    let mut index = Vec::new();
    let mut arc = 0u32;
    for &byte in &name[prefix.len()..] {
        arc = arc.checked_mul(128).context("设备状态响应异常")? | u32::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            index.push(arc);
            arc = 0;
        }
    }
    Ok((index, value))
}

/// Queries Brother's 32-byte raster status block over NIC-bound SNMPv1, gated by `permit`.
pub async fn query_brother_status_snmp(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    patience: SnmpPatience,
    permit: &WifiPermitLease,
) -> Result<[u8; 32]> {
    match snmp_get_bound(lease, target_ip, &BROTHER_STATUS_OID, patience, permit).await? {
        SnmpValue::Bytes(block) => block.try_into().ok().context("读取设备状态失败"),
        SnmpValue::Integer(_) => bail!("读取设备状态失败"),
    }
}

/// Queries Brother's full hardware serial number over NIC-bound SNMPv1, gated by `permit`.
pub async fn query_brother_serial_snmp(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    patience: SnmpPatience,
    permit: &WifiPermitLease,
) -> Option<String> {
    for oid in [&BROTHER_SERIAL_OID[..], &PRT_GENERAL_SERIAL_OID[..]] {
        if permit.is_revoked() {
            return None;
        }
        if let Ok(SnmpValue::Bytes(bytes)) =
            snmp_get_bound(lease, target_ip, oid, patience, permit).await
            && let Some(serial) = decode_clean_ascii(&bytes)
        {
            return Some(serial);
        }
    }
    None
}

/// Queries Brother QL2's raw 154-byte BSON media-chip document over NIC-bound SNMPv1.
pub async fn query_brother_ql2_media_chip_snmp(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    patience: SnmpPatience,
    permit: &WifiPermitLease,
) -> Result<Vec<u8>> {
    match snmp_get_bound(
        lease,
        target_ip,
        &BROTHER_QL2_MEDIA_CHIP_OID,
        patience,
        permit,
    )
    .await?
    {
        SnmpValue::Bytes(bytes) if !bytes.is_empty() => Ok(bytes),
        _ => bail!("耗材数据响应异常"),
    }
}

/// Wraps a raw QL2 BSON media-chip payload (as returned by SNMP) into the 5-byte DC1 response
/// envelope (`49 4C 00 <len_u16_le> + bson`) expected by the platform's unified
/// `DeviceProbeResult.raw_media_chip_b64` decoder.
pub fn wrap_ql2_bson_as_dc1(bson: &[u8]) -> Option<Vec<u8>> {
    let len = u16::try_from(bson.len()).ok()?;
    if len == 0 {
        return None;
    }
    let [lo, hi] = len.to_le_bytes();
    let mut out = Vec::with_capacity(5 + bson.len());
    out.extend_from_slice(&[QL2_DC1_CMD1, QL2_DC1_CMD2, QL2_DC1_RESULT_OK, lo, hi]);
    out.extend_from_slice(bson);
    Some(out)
}

/// Queries standard Host-Resources MIB `hrDeviceDescr.1` over NIC-bound SNMPv1, gated by `permit`.
pub async fn query_hr_device_descr_snmp(
    lease: &WifiLease,
    target_ip: Ipv4Addr,
    patience: SnmpPatience,
    permit: &WifiPermitLease,
) -> Option<String> {
    match snmp_get_bound(lease, target_ip, &HR_DEVICE_DESCR_OID, patience, permit).await {
        Ok(SnmpValue::Bytes(bytes)) => decode_clean_ascii(&bytes),
        _ => None,
    }
}

fn decode_clean_ascii(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let text = std::str::from_utf8(&bytes[..end]).ok()?.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    Some(text.to_owned())
}

/// Test helper: extracts the requested OID arcs from an SNMPv1 request packet.
#[cfg(test)]
pub(crate) fn requested_oid_arcs(packet: &[u8]) -> Result<Vec<u8>> {
    let (message, _) = ber_element(packet, 0x30)?;
    let (_, rest) = ber_element(message, 0x02)?;
    let (_, rest) = ber_element(rest, 0x04)?;
    let (pdu, _) = ber_element(rest, *rest.first().context("empty pdu")?)?;
    let (_, rest) = ber_element(pdu, 0x02)?;
    let (_, rest) = ber_element(rest, 0x02)?;
    let (_, rest) = ber_element(rest, 0x02)?;
    let (bindings, _) = ber_element(rest, 0x30)?;
    let (binding, _) = ber_element(bindings, 0x30)?;
    let (asked, _) = ber_element(binding, 0x06)?;
    Ok(asked.to_vec())
}

/// Test helper: builds a valid SNMPv1 GetResponse packet answering `request` with `value_tlv`.
#[cfg(test)]
pub(crate) fn build_snmp_test_reply(
    request: &[u8],
    oid_override: Option<&[u32]>,
    value_tlv: &[u8],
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
    let oid_bytes = oid_override.map_or_else(|| asked.to_vec(), encode_oid_arcs);
    let binding = ber_tlv(
        0x30,
        &[ber_tlv(0x06, &oid_bytes), value_tlv.to_vec()].concat(),
    );
    let pdu = ber_tlv(
        SNMP_PDU_GET_RESPONSE,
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
mod tests {
    use super::*;
    use crate::wifi::MockWifiEndpoints;
    use tokio::net::UdpSocket;

    // Exact wire bytes matching `src/protocol/snmp.rs::tests::REQUEST` for request id 7.
    const PLATFORM_REQUEST: [u8; 46] = [
        0x30, 0x2C, 0x02, 0x01, 0x00, 0x04, 0x06, b'p', b'u', b'b', b'l', b'i', b'c', 0xA0, 0x1F,
        0x02, 0x01, 0x07, 0x02, 0x01, 0x00, 0x02, 0x01, 0x00, 0x30, 0x14, 0x30, 0x12, 0x06, 0x0E,
        0x2B, 0x06, 0x01, 0x04, 0x01, 0x93, 0x03, 0x03, 0x03, 0x09, 0x01, 0x06, 0x01, 0x00, 0x05,
        0x00,
    ];

    #[test]
    fn snmp_request_matches_platform_bytes_and_decodes_multibyte_ber() {
        assert_eq!(
            encode_snmp_request(SNMP_PDU_GET, 7, &BROTHER_STATUS_OID),
            PLATFORM_REQUEST
        );

        // Multi-byte BER length (0x81 for 154-byte QL2 BSON chip, 0x82 for >= 256-byte payload).
        let bson_154 = vec![0xAB; 154];
        let req_chip = encode_snmp_request(SNMP_PDU_GET, 42, &BROTHER_QL2_MEDIA_CHIP_OID);
        let reply_154 = build_snmp_test_reply(&req_chip, None, &ber_tlv(0x04, &bson_154));
        let (oid, val) = decode_snmp_response(&reply_154, 42).unwrap();
        assert_eq!(oid, encode_oid_arcs(&BROTHER_QL2_MEDIA_CHIP_OID));
        assert_eq!(val, SnmpValue::Bytes(bson_154.clone()));

        let dc1 = wrap_ql2_bson_as_dc1(&bson_154).unwrap();
        assert_eq!(dc1.len(), 159);
        assert_eq!(&dc1[..5], &[0x49, 0x4C, 0x00, 154, 0x00]);
        assert_eq!(&dc1[5..], bson_154.as_slice());

        let long_300 = vec![0xCD; 300];
        let reply_300 = build_snmp_test_reply(&req_chip, None, &ber_tlv(0x04, &long_300));
        let (_, val_300) = decode_snmp_response(&reply_300, 42).unwrap();
        assert_eq!(val_300, SnmpValue::Bytes(long_300));
    }

    #[tokio::test]
    async fn bound_snmp_reads_status_serial_and_ql2_chip() {
        let srv = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = srv.local_addr().unwrap().port();
        let status_oid = encode_oid_arcs(&BROTHER_STATUS_OID);
        let serial_oid = encode_oid_arcs(&BROTHER_SERIAL_OID);
        let chip_oid = encode_oid_arcs(&BROTHER_QL2_MEDIA_CHIP_OID);

        let task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            for _ in 0..3 {
                let (n, from) = srv.recv_from(&mut buf).await.unwrap();
                let req = &buf[..n];
                let asked = requested_oid_arcs(req).unwrap();
                let payload = if asked == status_oid {
                    let mut frame = [0u8; 32];
                    frame[0] = 0x80;
                    frame[1] = 0x20;
                    frame[2] = 0x42;
                    frame[3] = 0x44;
                    frame[4] = 0x35;
                    ber_tlv(0x04, &frame)
                } else if asked == serial_oid {
                    ber_tlv(0x04, b"TESTSN00012345")
                } else if asked == chip_oid {
                    ber_tlv(0x04, &[0x55; 154])
                } else {
                    panic!("unexpected oid");
                };
                let reply = build_snmp_test_reply(req, None, &payload);
                srv.send_to(&reply, from).await.unwrap();
            }
        });

        let lease = WifiLease {
            nic_id: "wlan1".into(),
            interface_name: Some("wlan1".into()),
            if_index: Some(12),
            ssid: "DIRECT-12345_QL-2150NWB".into(),
            bssid: None,
            local_ip: Ipv4Addr::LOCALHOST,
            prefix_len: 24,
            dhcp_server_ip: Some(Ipv4Addr::LOCALHOST),
            gateway_ip: None,
            mock_endpoints: Some(MockWifiEndpoints {
                tcp_port: None,
                udp_port: None,
                snmp_port: Some(port),
            }),
        };

        let permit = WifiPermitLease::always_valid_for_unit_tests(&lease.nic_id);
        let status =
            query_brother_status_snmp(&lease, Ipv4Addr::LOCALHOST, SnmpPatience::BRIEF, &permit)
                .await
                .unwrap();
        assert_eq!(status[3], 0x44);
        assert_eq!(status[4], 0x35);

        let serial =
            query_brother_serial_snmp(&lease, Ipv4Addr::LOCALHOST, SnmpPatience::BRIEF, &permit)
                .await
                .unwrap();
        assert_eq!(serial, "TESTSN00012345");

        let chip = query_brother_ql2_media_chip_snmp(
            &lease,
            Ipv4Addr::LOCALHOST,
            SnmpPatience::BRIEF,
            &permit,
        )
        .await
        .unwrap();
        assert_eq!(chip.len(), 154);

        task.await.unwrap();
    }

    #[tokio::test]
    async fn late_snmp_reply_from_first_attempt_and_stray_packets_succeed() {
        let srv = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = srv.local_addr().unwrap().port();
        let mut frame = [0u8; 32];
        frame[0] = 0x80;
        frame[1] = 0x20;
        frame[2] = 0x42;
        frame[3] = 0x30;
        frame[4] = 0x70;
        frame[10] = 24;
        frame[11] = 0x01;
        let payload = ber_tlv(0x04, &frame);

        let task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            // Call 1: attempt 1 arrives, server waits for attempt 2 (meaning attempt 1 timed out),
            // then sends a stray mismatched packet followed by attempt 1's LATE reply.
            let (n1, from1) = srv.recv_from(&mut buf).await.unwrap();
            let req1 = buf[..n1].to_vec();
            let (_n2, from2) = srv.recv_from(&mut buf).await.unwrap();
            assert_eq!(from1, from2);

            let stray_req = encode_snmp_request(SNMP_PDU_GET, 0x0123_4567, &BROTHER_STATUS_OID);
            let stray_reply = build_snmp_test_reply(&stray_req, None, &payload);
            srv.send_to(&stray_reply, from1).await.unwrap();

            let late_reply1 = build_snmp_test_reply(&req1, None, &payload);
            srv.send_to(&late_reply1, from1).await.unwrap();
        });

        let lease = WifiLease {
            nic_id: "wlan1".into(),
            interface_name: Some("wlan1".into()),
            if_index: Some(12),
            ssid: "DIRECT-12345_PT-P950NW".into(),
            bssid: None,
            local_ip: Ipv4Addr::LOCALHOST,
            prefix_len: 24,
            dhcp_server_ip: Some(Ipv4Addr::LOCALHOST),
            gateway_ip: None,
            mock_endpoints: Some(MockWifiEndpoints {
                tcp_port: None,
                udp_port: None,
                snmp_port: Some(port),
            }),
        };

        let patience = SnmpPatience {
            attempts: 2,
            wait: Duration::from_millis(80),
        };
        let permit = WifiPermitLease::always_valid_for_unit_tests(&lease.nic_id);
        let got = query_brother_status_snmp(&lease, Ipv4Addr::LOCALHOST, patience, &permit)
            .await
            .expect("late attempt-1 reply arriving during attempt 2 must succeed");
        assert_eq!(got, frame);

        task.await.unwrap();
    }
}
