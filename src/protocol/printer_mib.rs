//! What any network printer reports about itself through the standard Host Resources MIB (RFC 2790):
//! model, activity and detected conditions. Vendor-neutral and read-only; a printer without an SNMP
//! agent simply yields nothing.
use super::snmp::{self, Patience, Value};
use serde_json::{Value as Json, json};
use std::net::{IpAddr, SocketAddr};

// hrPrinterStatus, hrPrinterDetectedErrorState and hrDeviceDescr, indexed by hrDeviceIndex.
const PRINTER_STATUS: [u32; 11] = [1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 1];
const DETECTED_ERRORS: [u32; 11] = [1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 2];
const DEVICE_DESCRIPTION: [u32; 11] = [1, 3, 6, 1, 2, 1, 25, 3, 2, 1, 3];

/// hrPrinterDetectedErrorState: (byte, mask, wording, whether printing cannot proceed).
const CONDITIONS: [(usize, u8, &str, bool); 15] = [
    (0, 0x80, "纸张或标签将尽", false),
    (0, 0x40, "缺纸或缺标签", true),
    (0, 0x20, "耗材将尽", false),
    (0, 0x10, "耗材用尽", true),
    (0, 0x08, "舱盖未关", true),
    (0, 0x04, "卡纸", true),
    (0, 0x02, "设备脱机", true),
    (0, 0x01, "需要维修", true),
    (1, 0x80, "进纸盒缺失", true),
    (1, 0x40, "出纸盒缺失", true),
    (1, 0x20, "耗材缺失", true),
    (1, 0x10, "出纸盒将满", false),
    (1, 0x08, "出纸盒已满", true),
    (1, 0x04, "进纸盒已空", true),
    (1, 0x02, "保养逾期", false),
];

fn activity(code: u32) -> &'static str {
    match code {
        3 => "空闲",
        4 => "打印中",
        5 => "预热中",
        _ => "未说明",
    }
}

fn conditions(bits: &[u8]) -> (Vec<&'static str>, Vec<&'static str>) {
    let (mut stopping, mut notes) = (Vec::new(), Vec::new());
    for (byte, mask, wording, stops) in CONDITIONS {
        if bits.get(byte).is_some_and(|value| value & mask != 0) {
            if stops { &mut stopping } else { &mut notes }.push(wording);
        }
    }
    (stopping, notes)
}

/// Device-reported facts as capability fields, or None when the printer has no usable agent.
/// The caller keeps its own verdict on whether data can be sent: these fields only inform.
pub async fn observe(address: IpAddr) -> Option<Json> {
    observe_at(SocketAddr::new(address, snmp::PORT)).await
}

/// The first printer the agent lists: its device index and hrPrinterStatus.
async fn printer(agent: SocketAddr) -> Option<(Vec<u32>, u32)> {
    match snmp::first(agent, &PRINTER_STATUS, Patience::BRIEF).await {
        Ok((index, Value::Integer(code))) if matches!(index.as_slice(), [1..=2_147_483_647]) => {
            Some((index, code))
        }
        _ => None,
    }
}

async fn description(agent: SocketAddr, index: &[u32]) -> Option<String> {
    let name = [&DEVICE_DESCRIPTION[..], index].concat();
    match snmp::get(agent, &name, Patience::BRIEF).await {
        Ok(Value::Bytes(text)) => String::from_utf8(text)
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| {
                !text.is_empty() && text.len() <= 120 && !text.chars().any(char::is_control)
            }),
        _ => None,
    }
}

/// What a device that lists itself as a printer calls itself, e.g. "Brother PT-P950NW".
pub async fn model(agent: SocketAddr) -> Option<String> {
    let (index, _) = printer(agent).await?;
    description(agent, &index).await
}

async fn observe_at(agent: SocketAddr) -> Option<Json> {
    let (index, code) = printer(agent).await?;
    let errors = [&DETECTED_ERRORS[..], &index].concat();
    let bits = match snmp::get(agent, &errors, Patience::BRIEF).await {
        Ok(Value::Bytes(bits)) => bits,
        _ => Vec::new(),
    };
    let model = description(agent, &index).await;
    let (stopping, notes) = conditions(&bits);
    let mut warnings: Vec<String> = stopping.iter().map(|item| (*item).to_owned()).collect();
    warnings.extend(notes.iter().map(|item| (*item).to_owned()));
    Some(json!({
        "status_source": "snmp_host_resources",
        "device_model": model,
        "device_activity": activity(code),
        "device_blocked": !stopping.is_empty(),
        "warnings": warnings,
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::snmp::tests::reply_with;
    use super::*;
    use tokio::net::UdpSocket;

    /// An agent holding one printer at device index 2: activity, detected conditions, description.
    pub(crate) async fn agent(code: u8, bits: &'static [u8], model: &'static [u8]) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        tokio::spawn(async move {
            let mut packet = [0_u8; 512];
            loop {
                let (size, from) = socket.recv_from(&mut packet).await.unwrap();
                let asked = &packet[..size];
                // Discovery also sends its Epson UDP probe to the print port number. In a test that
                // number can equal this agent's UDP port, so anything that is not SNMP is ignored.
                if asked.first() != Some(&0x30) {
                    continue;
                }
                let has = |column: &[u32]| {
                    let needle: Vec<u8> = column[2..].iter().map(|arc| *arc as u8).collect();
                    asked.windows(needle.len()).any(|part| part == needle)
                };
                let answer = if has(&PRINTER_STATUS) {
                    let name = [&PRINTER_STATUS[..], &[2]].concat();
                    reply_with(asked, Some(&name), &[0x02, 0x01, code])
                } else if has(&DETECTED_ERRORS) {
                    reply_with(asked, None, &[&[0x04, bits.len() as u8][..], bits].concat())
                } else {
                    reply_with(
                        asked,
                        None,
                        &[&[0x04, model.len() as u8][..], model].concat(),
                    )
                };
                socket.send_to(&answer, from).await.unwrap();
            }
        });
        address
    }

    #[tokio::test]
    async fn reject_non_scalar_host_resources_device_index() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        let reply = tokio::spawn(async move {
            let mut packet = [0; 512];
            let (size, peer) = socket.recv_from(&mut packet).await.unwrap();
            let name = [&PRINTER_STATUS[..], &[1, 2]].concat();
            let answer = reply_with(&packet[..size], Some(&name), &[2, 1, 3]);
            socket.send_to(&answer, peer).await.unwrap();
        });
        assert!(printer(address).await.is_none());
        reply.await.unwrap();
    }

    #[tokio::test]
    async fn an_idle_printer_reports_its_model_and_no_conditions() {
        let seen = observe_at(agent(3, &[0], b"Example LP-100 ").await)
            .await
            .unwrap();
        assert_eq!(seen["device_model"], "Example LP-100");
        assert_eq!(seen["device_activity"], "空闲");
        assert_eq!(seen["device_blocked"], false);
        assert_eq!(seen["warnings"], json!([]));
    }

    #[tokio::test]
    async fn detected_conditions_are_split_into_stops_and_notes() {
        // noPaper + doorOpen, and outputNearFull in the second byte.
        let seen = observe_at(agent(4, &[0x48, 0x10], b"\x01bad").await)
            .await
            .unwrap();
        assert_eq!(seen["device_activity"], "打印中");
        assert_eq!(seen["device_blocked"], true);
        assert_eq!(
            seen["warnings"],
            json!(["缺纸或缺标签", "舱盖未关", "出纸盒将满"])
        );
        assert_eq!(seen["device_model"], Json::Null); // Control characters are not a model name.
    }

    #[tokio::test(start_paused = true)]
    async fn a_printer_without_an_agent_yields_nothing_quickly() {
        let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let started = tokio::time::Instant::now();
        assert!(observe_at(silent.local_addr().unwrap()).await.is_none());
        let elapsed = started.elapsed();
        assert_eq!(elapsed, Patience::BRIEF.wait);
        assert!(elapsed < std::time::Duration::from_secs(2));
        let mut buf = [0_u8; 512];
        assert!(silent.try_recv(&mut buf).is_ok());
        assert!(silent.try_recv(&mut buf).is_err());
    }
}
