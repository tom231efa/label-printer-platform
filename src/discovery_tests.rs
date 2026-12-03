use super::*;
use crate::protocol::printer_mib::tests::agent;
use tokio::net::{TcpListener, UdpSocket};

fn config(allow_loopback: bool) -> Config {
    Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: "x".repeat(40),
        allow_loopback,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    }
}

/// A port nothing listens on.
async fn closed() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

async fn examine_local(ports: Ports) -> Option<Found> {
    examine(Ipv4Addr::LOCALHOST, ports, IppClient::new().unwrap()).await
}

#[test]
fn a_range_is_a_subnet_a_span_or_single_addresses() {
    let c = config(false);
    let all = addresses("192.168.7.0/24", &c).unwrap();
    assert_eq!(all.len(), 254);
    assert_eq!(all[0], Ipv4Addr::new(192, 168, 7, 1));
    assert_eq!(all[253], Ipv4Addr::new(192, 168, 7, 254));
    assert_eq!(addresses("192.168.7.77/24", &c).unwrap(), all);
    assert_eq!(addresses("10.0.0.8/31", &c).unwrap().len(), 2);
    assert_eq!(addresses("10.1.2.10-12", &c).unwrap().len(), 3);
    assert_eq!(addresses("10.1.2.250-10.1.3.5", &c).unwrap().len(), 12);
    assert_eq!(
        addresses("10.1.2.3，10.1.2.3 10.1.2.4", &c).unwrap(),
        [Ipv4Addr::new(10, 1, 2, 3), Ipv4Addr::new(10, 1, 2, 4)]
    );
    assert_eq!(addresses("172.16.0.0/22", &c).unwrap().len(), 1022);
}

#[test]
fn ranges_outside_the_lan_or_beyond_the_limit_are_refused() {
    let c = config(false);
    for range in [
        "",
        "8.8.8.0/24",
        "169.254.169.254",
        "169.254.170.2",
        "169.254.1.0/24",
        "100.100.100.200",
        "192.0.0.192",
        "127.0.0.1",
        "10.0.0.0/21",
        "10.0.0.0/8",
        "10.0.0.0/22 10.0.4.0/24",
        "10.0.0.9-3",
        "10.0.0.0/33",
        "printer.local",
        "fd00::1",
    ] {
        assert!(addresses(range, &c).is_err(), "{range}");
    }
    assert!(addresses("127.0.0.1", &config(true)).is_ok());
}

#[tokio::test]
async fn a_model_in_the_table_is_offered_its_native_connection_without_touching_its_print_port() {
    let snmp = agent(3, &[0], b"Brother PT-P950NW").await.port();
    // A listener that fails the test if anything connects to the print port.
    let print = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw = print.local_addr().unwrap().port();
    let touched = tokio::spawn(async move { print.accept().await.is_ok() });
    let found = examine_local(Ports {
        snmp,
        raw,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(found.adapter, Some("brother_raster"));
    assert_eq!(found.model, "PT-P950NW");
    assert_eq!(found.endpoint.as_deref(), Some("tcp://127.0.0.1:9100"));
    assert_eq!(found.media_width_mm, Some(24));
    assert_eq!(found.support, "device");
    assert!(!touched.is_finished());
}

#[tokio::test]
async fn an_unlisted_printer_with_a_raw_port_is_offered_as_raw() {
    let snmp = agent(3, &[0], b"Example LP-100").await.port();
    let print = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw = print.local_addr().unwrap().port();
    let found = examine_local(Ports {
        snmp,
        raw,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(found.adapter, Some("raw_tcp"));
    assert_eq!(
        (found.manufacturer.as_str(), found.model.as_str()),
        ("Example", "LP-100")
    );
    assert_eq!(found.endpoint, Some(format!("tcp://127.0.0.1:{raw}")));
    assert_eq!(found.support, "raw");
}

#[tokio::test]
async fn pt_9800pcn_is_discovered_natively_over_snmp_without_touching_tcp() {
    let snmp = agent(3, &[0], b"Brother PT-9800PCN").await.port();
    let print = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw = print.local_addr().unwrap().port();
    let touched = tokio::spawn(async move { print.accept().await.is_ok() });
    let found = examine_local(Ports {
        snmp,
        raw,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(found.adapter, Some("brother_raster"));
    assert_eq!(found.model, "PT-9800PCN");
    assert_eq!(found.endpoint.as_deref(), Some("tcp://127.0.0.1:9100"));
    assert_eq!(found.media_width_mm, Some(24));
    assert_eq!(found.support, "official");
    assert!(!touched.is_finished());
}

#[tokio::test]
async fn ql_and_fbpl_network_models_are_discovered_natively() {
    let snmp_ql = agent(3, &[0], b"Brother QL-820NWBc").await.port();
    let ql = examine_local(Ports {
        snmp: snmp_ql,
        raw: closed().await,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(ql.adapter, Some("brother_ql"));
    assert_eq!(ql.model, "QL-820NWB");
    assert_eq!(ql.media_width_mm, Some(62));
    assert_eq!(ql.support, "official");

    let snmp_fbpl = agent(3, &[0], b"Brother TD-4420TN").await.port();
    let fbpl = examine_local(Ports {
        snmp: snmp_fbpl,
        raw: closed().await,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(fbpl.adapter, Some("brother_fbpl"));
    assert_eq!(fbpl.model, "TD-4420TN");
    assert_eq!(fbpl.media_width_mm, None);
    assert_eq!(fbpl.support, "official");

    // SNMP-less networked FBPL printer (e.g. RJ-2055WB) is identified via `<ESC>!S` + `~!T`.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw_port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buf = [0_u8; 64];
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut acc = Vec::new();
                while let Ok(n) = stream.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    acc.extend_from_slice(&buf[..n]);
                    if acc.starts_with(&brother_fbpl::CMD_STATUS_EXTENDED) {
                        acc.drain(..3);
                        let _ = stream
                            .write_all(&[0x02, 0x40, 0x40, 0x40, 0x40, 0x03, 0x0D, 0x0A])
                            .await;
                    } else if acc.starts_with(brother_fbpl::CMD_MODEL_INQUIRY) {
                        acc.drain(..brother_fbpl::CMD_MODEL_INQUIRY.len());
                        let _ = stream.write_all(b"RJ-2055WB\r\n").await;
                    }
                }
            });
        }
    });
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let rj = examine_local(Ports {
        snmp: silent.local_addr().unwrap().port(),
        raw: raw_port,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(rj.adapter, Some("brother_fbpl"));
    assert_eq!(rj.model, "RJ-2055WB");
    assert_eq!(rj.media_width_mm, None);
    assert_eq!(rj.support, "official");
}

#[tokio::test]
async fn tdrj_aliases_dual_dpi_oem_snmp_and_tcp_fallback_are_discovered_natively() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 1. Standard Printer MIB alias ("Brother TD-4550DNWBFC") -> canonical TD-4550DNWB.
    let snmp_alias = agent(3, &[0], b"Brother TD-4550DNWBFC").await.port();
    let td = examine_local(Ports {
        snmp: snmp_alias,
        raw: closed().await,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(td.adapter, Some("brother_tdrj"));
    assert_eq!(td.model, "TD-4550DNWB");
    assert_eq!(td.media_width_mm, None);
    assert_eq!(td.support, "official");

    // 2. Ambiguous dual-DPI MIB name ("Brother TD-2350D") disambiguated via OEM SNMP 32B OID
    //    without touching TCP 9100.
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let dual_snmp = udp.local_addr().unwrap().port();
    let td2350_300 = crate::protocol::brother_tdrj::find_model("TD-2350D (300 dpi)").unwrap();
    let rj4250 = crate::protocol::brother_tdrj::find_model("RJ-4250WB").unwrap();
    let oem_tail: [u8; 7] = [0x03, 0x03, 0x09, 0x01, 0x06, 0x01, 0x00];
    let printer_status_oid: [u32; 11] = [1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 1];
    let printer_status_tail: Vec<u8> = printer_status_oid[2..].iter().map(|&a| a as u8).collect();
    let detected_err_tail: Vec<u8> = [1u32, 3, 6, 1, 2, 1, 25, 3, 5, 1, 2][2..]
        .iter()
        .map(|&a| a as u8)
        .collect();
    tokio::spawn(async move {
        let mut req = [0u8; 512];
        loop {
            let Ok((size, from)) = udp.recv_from(&mut req).await else {
                break;
            };
            let asked = &req[..size];
            if asked.first() != Some(&0x30) {
                continue;
            }
            let answer = if asked.windows(oem_tail.len()).any(|w| w == oem_tail) {
                let mut f = [0u8; 32];
                f[0..6].copy_from_slice(&[
                    0x80,
                    0x20,
                    0x42,
                    td2350_300.series_code,
                    td2350_300.model_code,
                    0x30,
                ]);
                let mut v = vec![0x04, 32];
                v.extend_from_slice(&f);
                crate::protocol::snmp::tests::reply_with(asked, None, &v)
            } else if asked
                .windows(printer_status_tail.len())
                .any(|w| w == printer_status_tail.as_slice())
            {
                let name = [&printer_status_oid[..], &[2]].concat();
                crate::protocol::snmp::tests::reply_with(asked, Some(&name), &[0x02, 0x01, 3])
            } else if asked
                .windows(detected_err_tail.len())
                .any(|w| w == detected_err_tail.as_slice())
            {
                crate::protocol::snmp::tests::reply_with(asked, None, &[0x04, 0x01, 0x00])
            } else {
                let name = b"Brother TD-2350D";
                let mut v = vec![0x04, name.len() as u8];
                v.extend_from_slice(name);
                crate::protocol::snmp::tests::reply_with(asked, None, &v)
            };
            let _ = udp.send_to(&answer, from).await;
        }
    });
    let guard = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let guard_port = guard.local_addr().unwrap().port();
    let touched = tokio::spawn(async move { guard.accept().await.is_ok() });
    let td2350 = examine_local(Ports {
        snmp: dual_snmp,
        raw: guard_port,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(td2350.adapter, Some("brother_tdrj"));
    assert_eq!(td2350.model, "TD-2350D (300 dpi)");
    assert_eq!(td2350.support, "official");
    assert!(!touched.is_finished(), "OEM SNMP must not touch TCP 9100");

    // 3. SNMP-less RJ-4250WB discovered via read-only TCP ESC i S 32B fallback.
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw_port = tcp.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buf = [0u8; 32];
        loop {
            let Ok((mut stream, _)) = tcp.accept().await else {
                break;
            };
            tokio::spawn(async move {
                if let Ok(n) = stream.read(&mut buf).await
                    && n >= 3
                    && buf[..3] == [0x1B, 0x69, 0x53]
                {
                    let mut f = [0u8; 32];
                    f[0..6].copy_from_slice(&[
                        0x80,
                        0x20,
                        0x42,
                        rj4250.series_code,
                        rj4250.model_code,
                        0x30,
                    ]);
                    let _ = stream.write_all(&f).await;
                }
            });
        }
    });
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let rj = examine_local(Ports {
        snmp: silent.local_addr().unwrap().port(),
        raw: raw_port,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(rj.adapter, Some("brother_tdrj"));
    assert_eq!(rj.model, "RJ-4250WB");
    assert_eq!(rj.support, "official");
}

#[tokio::test]
async fn an_open_port_without_an_identity_is_marked_unidentified_and_silence_is_nothing() {
    let print = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let snmp = silent.local_addr().unwrap().port();
    let found = examine_local(Ports {
        snmp,
        raw: print.local_addr().unwrap().port(),
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(found.support, "unidentified");
    assert_eq!(found.adapter, Some("raw_tcp"));
    let nothing = examine_local(Ports {
        snmp,
        raw: closed().await,
        ipp: closed().await,
    })
    .await;
    assert!(nothing.is_none());
}

/// A LabelWorks printer answering the identity query on UDP.
async fn labelworks(model: &'static str) -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut packet = [0_u8; 64];
        loop {
            let (size, from) = socket.recv_from(&mut packet).await.unwrap();
            assert_eq!((size, &packet[..4], packet[19]), (32, &b"TPRT"[..], 5));
            let mut answer = vec![0_u8; 96];
            answer[..4].copy_from_slice(b"tprt");
            answer[11] = 1;
            answer[15] = 32;
            answer[19] = 5;
            answer[23] = 64;
            answer[24..32].copy_from_slice(&packet[24..32]);
            answer[32..32 + model.len()].copy_from_slice(model.as_bytes());
            socket.send_to(&answer, from).await.unwrap();
        }
    });
    port
}

#[tokio::test]
async fn a_labelworks_printer_is_recognised_by_its_identity_answer() {
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let snmp = silent.local_addr().unwrap().port();
    let found = examine_local(Ports {
        snmp,
        raw: labelworks("EPSON LW-Z5000").await,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(found.adapter, Some("epson_labelworks"));
    assert_eq!(found.model, "LW-Z5000");
    assert_eq!(found.support, "device");
    let unlisted = examine_local(Ports {
        snmp,
        raw: labelworks("EPSON LW-0000X").await,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(
        (unlisted.adapter, unlisted.model.as_str()),
        (None, "LW-0000X")
    );
    // A model in the table without a network interface is reported as requiring the local agent.
    let local_only = examine_local(Ports {
        snmp,
        raw: labelworks("EPSON LW-Z900").await,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(local_only.adapter, None);
    assert_eq!(local_only.endpoint, None);
    assert_eq!(local_only.model, "LW-Z900");
    assert_eq!(local_only.support, "local_agent");
    assert_eq!(local_only.note, "需通过代理接入");
}

#[tokio::test]
async fn a_search_returns_what_answered_in_address_order() {
    let snmp = agent(3, &[0], b"Brother PT-P950NW").await.port();
    let ports = Ports {
        snmp,
        raw: closed().await,
        ipp: closed().await,
    };
    // The agent listens on 127.0.0.1 only; the neighbouring loopback addresses stay silent.
    let targets = addresses("127.0.0.1-3", &config(true)).unwrap();
    let found = scan(targets, ports, &IppClient::new().unwrap()).await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].address, Ipv4Addr::LOCALHOST);
}

#[tokio::test]
async fn ql2_network_models_are_discovered_via_mib_oem_snmp_and_tcp_fallback() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 1. Standard Printer MIB ("Brother QL-2140NW") -> native brother_ql2 without touching TCP.
    let snmp_mib = agent(3, &[0], b"Brother QL-2140NW").await.port();
    let guard = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let guard_port = guard.local_addr().unwrap().port();
    let touched = tokio::spawn(async move { guard.accept().await.is_ok() });
    let ql2140 = examine_local(Ports {
        snmp: snmp_mib,
        raw: guard_port,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(ql2140.adapter, Some("brother_ql2"));
    assert_eq!(ql2140.model, "QL-2140NW");
    assert_eq!(ql2140.media_width_mm, Some(62));
    assert_eq!(ql2140.support, "official");
    assert!(!touched.is_finished());

    // 2. USB-only QL-2010 reported via MIB -> marked local_agent.
    let snmp_usb = agent(3, &[0], b"Brother QL-2010").await.port();
    let ql2010 = examine_local(Ports {
        snmp: snmp_usb,
        raw: closed().await,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(ql2010.adapter, None);
    assert_eq!(ql2010.model, "QL-2010");
    assert_eq!(ql2010.support, "local_agent");
    assert_eq!(ql2010.note, "需通过代理接入");

    // 3. Ambiguous Brother MIB ("Brother QL-Series") resolved via OEM SNMP 32B (0x44, 0x35 -> QL-2150NWB).
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let oem_snmp = udp.local_addr().unwrap().port();
    let oem_tail: [u8; 7] = [0x03, 0x03, 0x09, 0x01, 0x06, 0x01, 0x00];
    let printer_status_oid: [u32; 11] = [1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 1];
    let printer_status_tail: Vec<u8> = printer_status_oid[2..].iter().map(|&a| a as u8).collect();
    let detected_err_tail: Vec<u8> = [1u32, 3, 6, 1, 2, 1, 25, 3, 5, 1, 2][2..]
        .iter()
        .map(|&a| a as u8)
        .collect();
    let ql2150 = &crate::protocol::brother_ql2::QL_2150NWB;
    tokio::spawn(async move {
        let mut req = [0u8; 512];
        loop {
            let Ok((size, from)) = udp.recv_from(&mut req).await else {
                break;
            };
            let asked = &req[..size];
            if asked.first() != Some(&0x30) {
                continue;
            }
            let answer = if asked.windows(oem_tail.len()).any(|w| w == oem_tail) {
                let mut f = [0u8; 32];
                f[0..6].copy_from_slice(&[
                    0x80,
                    0x20,
                    0x42,
                    ql2150.series_code,
                    ql2150.model_code,
                    0x30,
                ]);
                let mut v = vec![0x04, 32];
                v.extend_from_slice(&f);
                crate::protocol::snmp::tests::reply_with(asked, None, &v)
            } else if asked
                .windows(printer_status_tail.len())
                .any(|w| w == printer_status_tail.as_slice())
            {
                let name = [&printer_status_oid[..], &[2]].concat();
                crate::protocol::snmp::tests::reply_with(asked, Some(&name), &[0x02, 0x01, 3])
            } else if asked
                .windows(detected_err_tail.len())
                .any(|w| w == detected_err_tail.as_slice())
            {
                crate::protocol::snmp::tests::reply_with(asked, None, &[0x04, 0x01, 0x00])
            } else {
                let name = b"Brother QL-Series";
                let mut v = vec![0x04, name.len() as u8];
                v.extend_from_slice(name);
                crate::protocol::snmp::tests::reply_with(asked, None, &v)
            };
            let _ = udp.send_to(&answer, from).await;
        }
    });
    let guard2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let guard2_port = guard2.local_addr().unwrap().port();
    let touched2 = tokio::spawn(async move { guard2.accept().await.is_ok() });
    let found2150 = examine_local(Ports {
        snmp: oem_snmp,
        raw: guard2_port,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(found2150.adapter, Some("brother_ql2"));
    assert_eq!(found2150.model, "QL-2150NWB");
    assert_eq!(found2150.support, "official");
    assert!(!touched2.is_finished());

    // 4. SNMP-less QL-4150NWB discovered via read-only TCP ESC i S 32B fallback (0x44, 0x37).
    let ql4150 = &crate::protocol::brother_ql2::QL_4150NWB;
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw_port = tcp.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buf = [0u8; 32];
        loop {
            let Ok((mut stream, _)) = tcp.accept().await else {
                break;
            };
            tokio::spawn(async move {
                if let Ok(n) = stream.read(&mut buf).await
                    && n >= 3
                    && buf[..3] == [0x1B, 0x69, 0x53]
                {
                    let mut f = [0u8; 32];
                    f[0..6].copy_from_slice(&[
                        0x80,
                        0x20,
                        0x42,
                        ql4150.series_code,
                        ql4150.model_code,
                        0x30,
                    ]);
                    let _ = stream.write_all(&f).await;
                }
            });
        }
    });
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let found4150 = examine_local(Ports {
        snmp: silent.local_addr().unwrap().port(),
        raw: raw_port,
        ipp: closed().await,
    })
    .await
    .unwrap();
    assert_eq!(found4150.adapter, Some("brother_ql2"));
    assert_eq!(found4150.model, "QL-4150NWB");
    assert_eq!(found4150.media_width_mm, Some(62));
    assert_eq!(found4150.support, "official");
}
