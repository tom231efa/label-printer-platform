//! Minimal read-only SNMP v1 client: one object per request, GET or GETNEXT.
//!
//! Used for status that a printer only offers through its SNMP agent. Requests go to the agent with the
//! community `public`, the read-only default of printer agents; nothing is ever written by SNMP.
use anyhow::{Context, Result, bail, ensure};
use std::{net::SocketAddr, time::Duration};
use tokio::{net::UdpSocket, time::timeout};

pub const PORT: u16 = 161;
const COMMUNITY: &[u8] = b"public";
const GET: u8 = 0xA0;
const GET_NEXT: u8 = 0xA1;

/// How long to insist on an answer.
#[derive(Clone, Copy)]
pub struct Patience {
    pub attempts: usize,
    pub wait: Duration,
}
impl Patience {
    /// For status a print job depends on: a lost datagram is asked for once more.
    pub const FIRM: Self = Self {
        attempts: 2,
        wait: Duration::from_millis(1500),
    };
    /// For optional information: a printer without an agent must not slow the query down.
    pub const BRIEF: Self = Self {
        attempts: 1,
        wait: Duration::from_millis(700),
    };
}

#[derive(Debug, PartialEq, Eq)]
pub enum Value {
    Integer(u32),
    Bytes(Vec<u8>),
}

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    // Every element of a request is far below the 128-byte short-form limit.
    debug_assert!(body.len() < 0x80);
    let mut out = vec![tag, body.len() as u8];
    out.extend_from_slice(body);
    out
}

fn integer(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let start = bytes
        .iter()
        .position(|b| *b != 0)
        .unwrap_or(bytes.len() - 1);
    let mut body = Vec::with_capacity(5);
    if bytes[start] & 0x80 != 0 {
        body.push(0); // Keep the value positive.
    }
    body.extend_from_slice(&bytes[start..]);
    tlv(0x02, &body)
}

/// The encoded arcs of an object identifier, without tag and length.
fn arcs(oid: &[u32]) -> Vec<u8> {
    let mut body = vec![(oid[0] * 40 + oid[1]) as u8];
    for &arc in &oid[2..] {
        let mut groups = vec![(arc & 0x7f) as u8];
        let mut rest = arc >> 7;
        while rest != 0 {
            groups.push(0x80 | (rest & 0x7f) as u8);
            rest >>= 7;
        }
        body.extend(groups.iter().rev());
    }
    body
}

fn request(kind: u8, id: u32, oid: &[u32]) -> Vec<u8> {
    let binding = tlv(0x30, &[tlv(0x06, &arcs(oid)), tlv(0x05, &[])].concat());
    let pdu = tlv(
        kind,
        &[integer(id), integer(0), integer(0), tlv(0x30, &binding)].concat(),
    );
    tlv(0x30, &[integer(0), tlv(0x04, COMMUNITY), pdu].concat())
}

/// Takes one element with the expected tag off the front and returns (body, rest).
fn element(data: &[u8], tag: u8) -> Result<(&[u8], &[u8])> {
    ensure!(data.len() >= 2 && data[0] == tag, "设备状态响应异常");
    let (length, header) = match data[1] {
        n if n < 0x80 => (usize::from(n), 2),
        0x81 => (usize::from(*data.get(2).context("设备状态响应异常")?), 3),
        _ => bail!("设备状态响应异常"),
    };
    ensure!(data.len() >= header + length, "设备状态响应不完整");
    Ok((&data[header..header + length], &data[header + length..]))
}

fn unsigned(body: &[u8]) -> Result<u32> {
    ensure!(
        !body.is_empty() && body.len() <= 5 && body[0] & 0x80 == 0,
        "设备状态响应异常"
    );
    let value = body.iter().fold(0_u64, |acc, b| (acc << 8) | u64::from(*b));
    u32::try_from(value).context("设备状态响应异常")
}

fn whole_element(data: &[u8], tag: u8) -> Result<&[u8]> {
    let (body, rest) = element(data, tag)?;
    ensure!(rest.is_empty(), "设备状态响应异常");
    Ok(body)
}

/// Accepts only the error-free answer to this request and returns the object name with its value.
fn response(packet: &[u8], id: u32) -> Result<(&[u8], Value)> {
    let message = whole_element(packet, 0x30)?;
    let (version, rest) = element(message, 0x02)?;
    let (community, rest) = element(rest, 0x04)?;
    ensure!(
        unsigned(version)? == 0 && community == COMMUNITY,
        "设备状态响应不匹配"
    );
    let pdu = whole_element(rest, 0xA2)?;
    let (request_id, rest) = element(pdu, 0x02)?;
    ensure!(unsigned(request_id)? == id, "设备状态响应不匹配");
    let (error, rest) = element(rest, 0x02)?;
    ensure!(unsigned(error)? == 0, "设备不支持状态查询");
    let (index, rest) = element(rest, 0x02)?;
    ensure!(unsigned(index)? == 0, "设备状态响应异常");
    let bindings = whole_element(rest, 0x30)?;
    let binding = whole_element(bindings, 0x30)?;
    let (name, rest) = element(binding, 0x06)?;
    let value = match rest.first() {
        Some(0x02) => Value::Integer(unsigned(whole_element(rest, 0x02)?)?),
        Some(0x04) => Value::Bytes(whole_element(rest, 0x04)?.to_vec()),
        _ => bail!("设备状态响应异常"),
    };
    Ok((name, value))
}

async fn exchange(
    target: SocketAddr,
    kind: u8,
    oid: &[u32],
    patience: Patience,
) -> Result<(Vec<u8>, Value)> {
    let local: SocketAddr = if target.is_ipv4() {
        "0.0.0.0:0".parse()?
    } else {
        "[::]:0".parse()?
    };
    let socket = UdpSocket::bind(local).await?;
    socket.connect(target).await?;
    for _ in 0..patience.attempts {
        let id = uuid::Uuid::new_v4().as_fields().0 & 0x7fff_ffff;
        socket.send(&request(kind, id, oid)).await?;
        let mut packet = [0_u8; 1024];
        match timeout(patience.wait, socket.recv(&mut packet)).await {
            Ok(Ok(size)) => {
                let (name, value) = response(&packet[..size], id)?;
                return Ok((name.to_vec(), value));
            }
            Ok(Err(error)) => return Err(error).context("无法连接设备"),
            Err(_) => {}
        }
    }
    bail!("查询设备状态超时")
}

/// Reads exactly this object.
pub async fn get(target: SocketAddr, oid: &[u32], patience: Patience) -> Result<Value> {
    let (name, value) = exchange(target, GET, oid, patience).await?;
    ensure!(name == arcs(oid), "设备状态响应不匹配");
    Ok(value)
}

/// Reads the first instance below `column` and returns its index arcs with the value.
pub async fn first(
    target: SocketAddr,
    column: &[u32],
    patience: Patience,
) -> Result<(Vec<u32>, Value)> {
    let (name, value) = exchange(target, GET_NEXT, column, patience).await?;
    let prefix = arcs(column);
    ensure!(
        name.len() > prefix.len() && name.starts_with(&prefix),
        "设备不支持状态查询"
    );
    ensure!(
        name.last().is_some_and(|b| b & 0x80 == 0),
        "设备状态响应异常"
    );
    // Each arc ends with a byte whose high bit is clear, so the prefix ends on an arc boundary.
    let mut index = Vec::new();
    let mut arc = 0_u32;
    for byte in &name[prefix.len()..] {
        arc = arc.checked_mul(128).context("设备状态响应异常")? | u32::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            index.push(arc);
            arc = 0;
        }
    }
    Ok((index, value))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    const BROTHER_STATUS: [u32; 14] = [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 6, 1, 0];
    // The request a PT-P950NW answered, with request id 7.
    const REQUEST: [u8; 46] = [
        0x30, 0x2c, 0x02, 0x01, 0x00, 0x04, 0x06, b'p', b'u', b'b', b'l', b'i', b'c', 0xa0, 0x1f,
        0x02, 0x01, 0x07, 0x02, 0x01, 0x00, 0x02, 0x01, 0x00, 0x30, 0x14, 0x30, 0x12, 0x06, 0x0e,
        0x2b, 0x06, 0x01, 0x04, 0x01, 0x93, 0x03, 0x03, 0x03, 0x09, 0x01, 0x06, 0x01, 0x00, 0x05,
        0x00,
    ];

    /// The answer of an agent to `packet`: `value` (already encoded) under the object `name`, or under the
    /// requested name when `name` is None.
    pub(crate) fn reply_with(packet: &[u8], name: Option<&[u32]>, value: &[u8]) -> Vec<u8> {
        let (message, _) = element(packet, 0x30).unwrap();
        let (_, rest) = element(message, 0x02).unwrap();
        let (_, rest) = element(rest, 0x04).unwrap();
        let (pdu, _) = element(rest, rest[0]).unwrap();
        let (id, rest) = element(pdu, 0x02).unwrap();
        let (_, rest) = element(rest, 0x02).unwrap();
        let (_, rest) = element(rest, 0x02).unwrap();
        let (bindings, _) = element(rest, 0x30).unwrap();
        let (binding, _) = element(bindings, 0x30).unwrap();
        let (asked, _) = element(binding, 0x06).unwrap();
        let name = name.map_or_else(|| asked.to_vec(), arcs);
        let binding = tlv(0x30, &[tlv(0x06, &name), value.to_vec()].concat());
        let pdu = tlv(
            0xA2,
            &[tlv(0x02, id), integer(0), integer(0), tlv(0x30, &binding)].concat(),
        );
        tlv(0x30, &[integer(0), tlv(0x04, COMMUNITY), pdu].concat())
    }

    /// An octet-string answer under the requested name.
    pub(crate) fn reply(packet: &[u8], bytes: &[u8]) -> Vec<u8> {
        reply_with(packet, None, &tlv(0x04, bytes))
    }

    #[test]
    fn request_is_a_plain_v1_get_of_one_object() {
        assert_eq!(request(GET, 7, &BROTHER_STATUS), REQUEST);
        let mut next = REQUEST;
        next[13] = GET_NEXT;
        assert_eq!(request(GET_NEXT, 7, &BROTHER_STATUS), next);
        assert_eq!(integer(0x80), [0x02, 0x02, 0x00, 0x80]);
        assert_eq!(integer(0x7fff_ffff), [0x02, 0x04, 0x7f, 0xff, 0xff, 0xff]);
    }

    #[test]
    fn only_the_matching_error_free_answer_is_accepted() {
        let frame = [0x5a_u8; 32];
        let asked = request(GET, 7, &BROTHER_STATUS);
        let good = reply(&asked, &frame);
        let (name, value) = response(&good, 7).unwrap();
        assert_eq!(name, arcs(&BROTHER_STATUS));
        assert_eq!(value, Value::Bytes(frame.to_vec()));
        assert!(response(&good, 8).is_err());
        for offset in [4, 7, 23] {
            // Version, community and error-index belong to the same request.
            let mut other = good.clone();
            other[offset] ^= 1;
            assert!(response(&other, 7).is_err());
        }
        let mut extra = good.clone();
        extra.push(0);
        assert!(response(&extra, 7).is_err());
        assert!(response(&good[..good.len() - 1], 7).is_err());
        let mut refused = good.clone();
        refused[20] = 2; // error-status noSuchName
        assert!(response(&refused, 7).is_err());
        assert!(response(&asked, 7).is_err());
        let number = reply_with(&asked, None, &integer(3));
        assert_eq!(response(&number, 7).unwrap().1, Value::Integer(3));
        let null = reply_with(&asked, None, &tlv(0x05, &[]));
        assert!(response(&null, 7).is_err());
    }

    #[tokio::test]
    async fn get_insists_on_the_asked_object_and_first_returns_the_instance_index() {
        let agent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let target = agent.local_addr().unwrap();
        let column = [1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 1];
        let peer = tokio::spawn(async move {
            let mut packet = [0_u8; 512];
            for name in [
                Some(&[1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 1, 300][..]),
                Some(&[1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 2, 1][..]), // Next column: no instance.
                Some(&[1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 2, 1][..]), // GET answered with another object.
                None,
            ] {
                let (size, from) = agent.recv_from(&mut packet).await.unwrap();
                let answer = reply_with(&packet[..size], name, &integer(4));
                agent.send_to(&answer, from).await.unwrap();
            }
        });
        let (index, value) = first(target, &column, Patience::BRIEF).await.unwrap();
        assert_eq!((index, value), (vec![300], Value::Integer(4)));
        assert!(first(target, &column, Patience::BRIEF).await.is_err());
        assert!(get(target, &column, Patience::BRIEF).await.is_err());
        assert_eq!(
            get(target, &column, Patience::BRIEF).await.unwrap(),
            Value::Integer(4)
        );
        peer.await.unwrap();
    }

    #[tokio::test]
    async fn a_lost_datagram_is_asked_for_once_more_and_silence_is_an_error() {
        let agent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let target = agent.local_addr().unwrap();
        let peer = tokio::spawn(async move {
            let mut packet = [0_u8; 512];
            agent.recv_from(&mut packet).await.unwrap(); // First request is dropped.
            let (size, from) = agent.recv_from(&mut packet).await.unwrap();
            agent
                .send_to(&reply(&packet[..size], &[1, 2, 3]), from)
                .await
                .unwrap();
            agent
        });
        let value = get(target, &BROTHER_STATUS, Patience::FIRM).await.unwrap();
        assert_eq!(value, Value::Bytes(vec![1, 2, 3]));
        let agent = peer.await.unwrap();
        assert!(get(target, &BROTHER_STATUS, Patience::BRIEF).await.is_err());
        drop(agent);
    }
}
