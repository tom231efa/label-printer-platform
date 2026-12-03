//! Pure-Rust Bluetooth Core Specification (Vol 3, Part B) SDP client PDU encoder and Data Element
//! parser for resolving the RFCOMM channel of Serial Port Profile (`0x1101`).
//!
//! Kept platform-independent so wire encoding, continuation reassembly, and malformed-frame
//! handling are unit-tested on every OS.

const PDU_ERROR_RESPONSE: u8 = 0x01;
const PDU_SERVICE_SEARCH_ATTR_REQ: u8 = 0x06;
const PDU_SERVICE_SEARCH_ATTR_RSP: u8 = 0x07;

const UUID16_RFCOMM: u16 = 0x0003;
const UUID16_SPP: u16 = 0x1101;
const ATTR_PROTOCOL_DESCRIPTOR_LIST: u16 = 0x0004;
const MAX_ATTR_BYTE_COUNT: u16 = 0x0200;
const MAX_CONTINUATION_LEN: usize = 16;
const MAX_PARSE_DEPTH: usize = 8;

/// Standard Bluetooth Base UUID suffix (`-0000-1000-8000-00805F9B34FB`) for 128-bit RFCOMM match.
const RFCOMM_UUID128: [u8; 16] = [
    0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB,
];

/// Builds an `SDP_ServiceSearchAttributeRequest` (PDU `0x06`) querying `ProtocolDescriptorList`
/// (`0x0004`) for Serial Port Profile (`UUID16 0x1101`).
pub fn build_spp_channel_request(transaction_id: u16, continuation: &[u8]) -> Option<Vec<u8>> {
    if continuation.len() > MAX_CONTINUATION_LEN {
        return None;
    }
    // ServiceSearchPattern: DES(len=3) { UUID16(0x1101) }
    let search_pattern = [
        0x35,
        0x03,
        0x19,
        (UUID16_SPP >> 8) as u8,
        (UUID16_SPP & 0xFF) as u8,
    ];
    // AttributeIDList: DES(len=3) { Uint16(0x0004) }
    let attr_list = [
        0x35,
        0x03,
        0x09,
        (ATTR_PROTOCOL_DESCRIPTOR_LIST >> 8) as u8,
        (ATTR_PROTOCOL_DESCRIPTOR_LIST & 0xFF) as u8,
    ];
    let param_len = search_pattern.len() + 2 + attr_list.len() + 1 + continuation.len();
    let mut pdu = Vec::with_capacity(5 + param_len);
    pdu.push(PDU_SERVICE_SEARCH_ATTR_REQ);
    pdu.extend_from_slice(&transaction_id.to_be_bytes());
    pdu.extend_from_slice(&(param_len as u16).to_be_bytes());
    pdu.extend_from_slice(&search_pattern);
    pdu.extend_from_slice(&MAX_ATTR_BYTE_COUNT.to_be_bytes());
    pdu.extend_from_slice(&attr_list);
    pdu.push(continuation.len() as u8);
    pdu.extend_from_slice(continuation);
    Some(pdu)
}

/// Parses one `SDP_ServiceSearchAttributeResponse` (PDU `0x07`) fragment.
///
/// Returns `(attribute_lists_chunk, continuation_state)` on success.
pub fn parse_sdp_response_fragment(
    pdu: &[u8],
    expected_tx_id: u16,
) -> Result<(Vec<u8>, Vec<u8>), &'static str> {
    if pdu.len() < 5 {
        return Err("SDP 响应过短");
    }
    let pdu_id = pdu[0];
    let tx_id = u16::from_be_bytes([pdu[1], pdu[2]]);
    let param_len = usize::from(u16::from_be_bytes([pdu[3], pdu[4]]));
    if tx_id != expected_tx_id {
        return Err("SDP 事务号不匹配");
    }
    if 5 + param_len > pdu.len() {
        return Err("SDP 响应长度越界");
    }
    if pdu_id == PDU_ERROR_RESPONSE {
        return Err("SDP 查询被设备拒绝");
    }
    if pdu_id != PDU_SERVICE_SEARCH_ATTR_RSP {
        return Err("SDP 响应类型无效");
    }

    let params = &pdu[5..5 + param_len];
    if params.len() < 3 {
        return Err("SDP 参数过短");
    }
    let list_len = usize::from(u16::from_be_bytes([params[0], params[1]]));
    let cont_offset = 2 + list_len;
    if cont_offset >= params.len() {
        return Err("SDP 属性列表长度越界");
    }
    let cont_len = usize::from(params[cont_offset]);
    if cont_len > MAX_CONTINUATION_LEN || cont_offset + 1 + cont_len > params.len() {
        return Err("SDP 续传状态无效");
    }
    let chunk = params[2..cont_offset].to_vec();
    let continuation = params[cont_offset + 1..cont_offset + 1 + cont_len].to_vec();
    Ok((chunk, continuation))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DataElement<'a> {
    Uint(u64),
    Uuid(&'a [u8]),
    Sequence(&'a [u8]),
    Other,
}

fn read_element<'a>(input: &'a [u8], depth: usize) -> Option<(DataElement<'a>, &'a [u8])> {
    if depth > MAX_PARSE_DEPTH || input.is_empty() {
        return None;
    }
    let header = input[0];
    let type_desc = header >> 3;
    let size_idx = header & 0x07;
    let rest = &input[1..];

    let (payload_len, after_len) = if type_desc == 0 && size_idx == 0 {
        (0usize, rest)
    } else {
        match size_idx {
            0 => (1, rest),
            1 => (2, rest),
            2 => (4, rest),
            3 => (8, rest),
            4 => (16, rest),
            5 => {
                let len = usize::from(*rest.first()?);
                (len, &rest[1..])
            }
            6 => {
                if rest.len() < 2 {
                    return None;
                }
                let len = usize::from(u16::from_be_bytes([rest[0], rest[1]]));
                (len, &rest[2..])
            }
            7 => {
                if rest.len() < 4 {
                    return None;
                }
                let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
                (len, &rest[4..])
            }
            _ => return None,
        }
    };

    if payload_len > after_len.len() {
        return None;
    }
    let (payload, tail) = after_len.split_at(payload_len);
    let elem = match type_desc {
        1 => {
            if payload.len() > 8 {
                DataElement::Other
            } else {
                let mut val = 0u64;
                for &b in payload {
                    val = (val << 8) | u64::from(b);
                }
                DataElement::Uint(val)
            }
        }
        3 => DataElement::Uuid(payload),
        6 | 7 => DataElement::Sequence(payload),
        _ => DataElement::Other,
    };
    Some((elem, tail))
}

fn is_rfcomm_uuid(bytes: &[u8]) -> bool {
    match bytes.len() {
        2 => u16::from_be_bytes([bytes[0], bytes[1]]) == UUID16_RFCOMM,
        4 => {
            u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == u32::from(UUID16_RFCOMM)
        }
        16 => bytes == RFCOMM_UUID128,
        _ => false,
    }
}

/// Extracts the RFCOMM channel number (`1..=30`) from a reassembled SDP `AttributeLists` byte
/// buffer returned by `SDP_ServiceSearchAttributeResponse`.
pub fn extract_rfcomm_channel_from_attribute_lists(data: &[u8]) -> Option<u8> {
    let (DataElement::Sequence(mut outer), _) = read_element(data, 0)? else {
        return None;
    };
    while !outer.is_empty() {
        let (elem, next_outer) = read_element(outer, 1)?;
        outer = next_outer;
        let DataElement::Sequence(mut record) = elem else {
            continue;
        };
        while !record.is_empty() {
            let (attr_id_elem, after_id) = read_element(record, 2)?;
            let (attr_val_elem, next_record) = read_element(after_id, 2)?;
            record = next_record;
            if attr_id_elem == DataElement::Uint(u64::from(ATTR_PROTOCOL_DESCRIPTOR_LIST))
                && let DataElement::Sequence(proto_list) = attr_val_elem
                && let Some(ch) = parse_protocol_descriptor_list(proto_list)
            {
                return Some(ch);
            }
        }
    }
    None
}

fn parse_protocol_descriptor_list(mut list: &[u8]) -> Option<u8> {
    while !list.is_empty() {
        let (entry, next) = read_element(list, 3)?;
        list = next;
        let DataElement::Sequence(entry_bytes) = entry else {
            continue;
        };
        let (proto_uuid, after_uuid) = read_element(entry_bytes, 4)?;
        if let DataElement::Uuid(uuid_bytes) = proto_uuid
            && is_rfcomm_uuid(uuid_bytes)
            && let Some((DataElement::Uint(ch), _)) = read_element(after_uuid, 4)
            && (1..=30).contains(&ch)
        {
            return Some(ch as u8);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spp_attribute_lists(channel: u8) -> Vec<u8> {
        // DES { DES { Uint16(0x0004), DES { DES { UUID16(0x0100) }, DES { UUID16(0x0003), Uint8(ch) } } } }
        vec![
            0x35, 0x13, // Outer DES (19B)
            0x35, 0x11, // Service record DES (17B)
            0x09, 0x00, 0x04, // Attr ID 0x0004 (ProtocolDescriptorList)
            0x35, 0x0C, // ProtocolDescriptorList DES (12B)
            0x35, 0x03, 0x19, 0x01, 0x00, // L2CAP (0x0100)
            0x35, 0x05, 0x19, 0x00, 0x03, 0x08, channel, // RFCOMM (0x0003), channel
        ]
    }

    #[test]
    fn builds_valid_sdp_request_with_and_without_continuation() {
        let req = build_spp_channel_request(0x0001, &[]).unwrap();
        assert_eq!(
            req,
            vec![
                0x06, 0x00, 0x01, 0x00, 0x0D, // PDU=0x06, tx=1, param_len=13
                0x35, 0x03, 0x19, 0x11, 0x01, // ServiceSearchPattern: SPP
                0x02, 0x00, // MaxAttributeByteCount = 512
                0x35, 0x03, 0x09, 0x00, 0x04, // AttributeIDList: ProtocolDescriptorList
                0x00, // ContinuationState len = 0
            ]
        );
        let cont = build_spp_channel_request(0x0002, &[0xAA, 0xBB]).unwrap();
        assert_eq!(&cont[cont.len() - 3..], &[0x02, 0xAA, 0xBB]);
        assert!(build_spp_channel_request(1, &[0u8; 17]).is_none());
    }

    #[test]
    fn parses_single_and_fragmented_sdp_responses_and_extracts_rfcomm_channel() {
        let attrs = sample_spp_attribute_lists(4);
        assert_eq!(extract_rfcomm_channel_from_attribute_lists(&attrs), Some(4));

        // Split across 2 SDP continuation fragments.
        let (part1, part2) = attrs.split_at(9);
        let mut rsp1 = vec![0x07, 0x00, 0x01];
        let p1_len = 2 + part1.len() + 1 + 2;
        rsp1.extend_from_slice(&(p1_len as u16).to_be_bytes());
        rsp1.extend_from_slice(&(part1.len() as u16).to_be_bytes());
        rsp1.extend_from_slice(part1);
        rsp1.push(0x02);
        rsp1.extend_from_slice(&[0xDE, 0xAD]);

        let (chunk1, cont1) = parse_sdp_response_fragment(&rsp1, 1).unwrap();
        assert_eq!(chunk1, part1);
        assert_eq!(cont1, vec![0xDE, 0xAD]);

        let mut rsp2 = vec![0x07, 0x00, 0x02];
        let p2_len = 2 + part2.len() + 1;
        rsp2.extend_from_slice(&(p2_len as u16).to_be_bytes());
        rsp2.extend_from_slice(&(part2.len() as u16).to_be_bytes());
        rsp2.extend_from_slice(part2);
        rsp2.push(0x00);

        let (chunk2, cont2) = parse_sdp_response_fragment(&rsp2, 2).unwrap();
        assert!(cont2.is_empty());

        let mut full = chunk1;
        full.extend_from_slice(&chunk2);
        assert_eq!(extract_rfcomm_channel_from_attribute_lists(&full), Some(4));
    }

    #[test]
    fn supports_uuid128_rfcomm_and_rejects_invalid_channel_or_error_pdu() {
        let mut uuid128_attrs = vec![
            0x35, 0x1C, // Outer DES (28B)
            0x35, 0x1A, // Service DES (26B)
            0x09, 0x00, 0x04, // Attr 0x0004
            0x35, 0x15, // ProtoList DES (21B)
            0x35, 0x13, // Entry DES (19B)
            0x1C, // UUID128
        ];
        uuid128_attrs.extend_from_slice(&RFCOMM_UUID128);
        uuid128_attrs.extend_from_slice(&[0x08, 0x0B]); // Uint8(11)
        assert_eq!(
            extract_rfcomm_channel_from_attribute_lists(&uuid128_attrs),
            Some(11)
        );

        // Out-of-range RFCOMM channels (0 or 31) are rejected.
        assert_eq!(
            extract_rfcomm_channel_from_attribute_lists(&sample_spp_attribute_lists(0)),
            None
        );
        assert_eq!(
            extract_rfcomm_channel_from_attribute_lists(&sample_spp_attribute_lists(31)),
            None
        );

        // SDP ErrorResponse (PDU 0x01) is rejected.
        let err_pdu = [0x01, 0x00, 0x05, 0x00, 0x02, 0x00, 0x03];
        assert!(parse_sdp_response_fragment(&err_pdu, 5).is_err());
        assert!(parse_sdp_response_fragment(&err_pdu, 6).is_err());
    }
}
