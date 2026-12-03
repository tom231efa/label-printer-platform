use super::super::{
    IO_TIMEOUT,
    tests::{bind_tcp_udp_pair, reply, status_payload},
};
use super::*;
use std::{
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::net::UdpSocket;

// Real LW-Z5000 Ethernet reply frames observed on 2026-11-29.
const REAL_READ_HCD_1: [u8; 12] = [
    0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x11, 0x10, 0x3b, 0x01, 0x3b, 0xd3,
];
const REAL_READ_PO_0: [u8; 12] = [
    0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x09, 0x10, 0x3b, 0x00, 0x3b, 0xca,
];
const REAL_WRITE_HCD_OK: [u8; 13] = [
    0x43, 0x52, 0x3b, 0x08, 0x00, 0x3b, 0x11, 0x10, 0x3b, 0x00, 0x00, 0x3b, 0xd2,
];
const REAL_WRITE_PO_OK: [u8; 13] = [
    0x43, 0x52, 0x3b, 0x08, 0x00, 0x3b, 0x09, 0x10, 0x3b, 0x00, 0x00, 0x3b, 0xca,
];

fn identity(name: &[u8]) -> Vec<u8> {
    let mut info = vec![0; 64];
    info[..name.len()].copy_from_slice(name);
    info
}

fn cf_reply(setting: DeviceSetting, value: u8) -> [u8; 12] {
    encode_setting_write_record(setting, value).unwrap()
}

fn cr_reply(setting: DeviceSetting, result: u16) -> [u8; 13] {
    let [id_lo, id_hi] = setting.item_id().to_le_bytes();
    let [res_lo, res_hi] = result.to_le_bytes();
    let mut frame = [
        b'C', b'R', b';', 0x08, 0x00, b';', id_lo, id_hi, b';', res_lo, res_hi, b';', 0,
    ];
    frame[12] = frame[5..12]
        .iter()
        .fold(0_u8, |sum, byte| sum.wrapping_add(*byte));
    frame
}

fn spawn_standard_udp(
    udp: UdpSocket,
    model_name: &'static [u8],
    tcp_closed: Option<Arc<AtomicBool>>,
) -> tokio::task::JoinHandle<Vec<u32>> {
    tokio::spawn(async move {
        let mut seen = Vec::new();
        loop {
            let mut packet = [0; 32];
            let (_, peer) = timeout(IO_TIMEOUT, udp.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            seen.push(command);
            let payload = match command {
                5 => identity(model_name),
                1 => status_payload(0, 0).to_vec(),
                2 => vec![0x02, 0x00, 0x00],
                3 => {
                    if let Some(flag) = &tcp_closed {
                        // Allow brief scheduling turn for peer read_to_end to observe FIN.
                        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                        while !flag.load(Ordering::SeqCst) && tokio::time::Instant::now() < deadline
                        {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        assert!(
                            flag.load(Ordering::SeqCst),
                            "TCP must be closed before UDP 3 release"
                        );
                    }
                    vec![0x03, 0x00, 0x00]
                }
                _ => panic!("unexpected UDP command {command}"),
            };
            udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            if command == 3 {
                break;
            }
        }
        seen
    })
}

async fn expect_exact(stream: &mut TcpStream, expected: &[u8]) {
    let mut buf = vec![0; expected.len()];
    timeout(IO_TIMEOUT, stream.read_exact(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(buf, expected);
}

#[tokio::test]
async fn read_settings_matches_real_lw_z5000_wire_sequence_and_supports_lw_z5010() {
    for (model, id_bytes) in [
        ("LW-Z5000", b"EPSON LW-Z5000".as_slice()),
        ("LW-Z5010", b"EPSON LW-Z5010".as_slice()),
    ] {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_closed = Arc::new(AtomicBool::new(false));
        let tcp_closed_clone = tcp_closed.clone();

        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = timeout(IO_TIMEOUT, tcp.accept()).await.unwrap().unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(
                &mut stream,
                &encode_setting_read(DeviceSetting::HalfCutDepth),
            )
            .await;
            stream.write_all(&REAL_READ_HCD_1).await.unwrap();
            expect_exact(
                &mut stream,
                &encode_setting_read(DeviceSetting::PowerOffTimer),
            )
            .await;
            stream.write_all(&REAL_READ_PO_0).await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_END).await;
            let mut trailing = Vec::new();
            timeout(IO_TIMEOUT, stream.read_to_end(&mut trailing))
                .await
                .unwrap()
                .unwrap();
            assert!(
                trailing.is_empty(),
                "unexpected trailing bytes: {trailing:02X?}"
            );
            tcp_closed_clone.store(true, Ordering::SeqCst);
        });
        let udp_peer = spawn_standard_udp(udp, id_bytes, Some(tcp_closed));

        let outcome = read_settings_at_with_timeout(target, model, IO_TIMEOUT)
            .await
            .unwrap();
        assert_eq!(
            outcome.settings,
            DeviceSettings {
                half_cut_depth: Some(1),
                power_off: Some(0),
            }
        );
        assert_eq!(outcome.status.status, 0);
        tcp_peer.await.unwrap();
        let commands = udp_peer.await.unwrap();
        assert_eq!(commands, [5, 1, 2, 1, 3]);
    }
}

#[tokio::test]
async fn write_setting_writes_checks_cr_and_reads_back_in_same_session() {
    for (setting, value, cr_bytes, cf_bytes) in [
        (
            DeviceSetting::HalfCutDepth,
            1_u8,
            REAL_WRITE_HCD_OK,
            REAL_READ_HCD_1,
        ),
        (
            DeviceSetting::PowerOffTimer,
            0_u8,
            REAL_WRITE_PO_OK,
            REAL_READ_PO_0,
        ),
        (
            DeviceSetting::HalfCutDepth,
            4_u8,
            cr_reply(DeviceSetting::HalfCutDepth, 0),
            cf_reply(DeviceSetting::HalfCutDepth, 4),
        ),
    ] {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_closed = Arc::new(AtomicBool::new(false));
        let tcp_closed_clone = tcp_closed.clone();

        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = timeout(IO_TIMEOUT, tcp.accept()).await.unwrap().unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(&mut stream, &DEVICE_SETTING_WRITE_PREFIX).await;
            expect_exact(
                &mut stream,
                &encode_setting_write_record(setting, value).unwrap(),
            )
            .await;
            stream.write_all(&cr_bytes).await.unwrap();
            expect_exact(&mut stream, &encode_setting_read(setting)).await;
            stream.write_all(&cf_bytes).await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_END).await;
            let mut trailing = Vec::new();
            timeout(IO_TIMEOUT, stream.read_to_end(&mut trailing))
                .await
                .unwrap()
                .unwrap();
            assert!(trailing.is_empty());
            tcp_closed_clone.store(true, Ordering::SeqCst);
        });
        let udp_peer = spawn_standard_udp(udp, b"EPSON LW-Z5000", Some(tcp_closed));

        let readback =
            write_setting_at_with_timeout(target, "LW-Z5000", setting, value, IO_TIMEOUT)
                .await
                .unwrap();
        assert_eq!(readback, value);
        tcp_peer.await.unwrap();
        assert_eq!(udp_peer.await.unwrap(), [5, 1, 2, 1, 3]);
    }
}

#[tokio::test]
async fn nonzero_result_bad_checksum_and_item_mismatch_still_end_session_and_release() {
    // 1. Write CR; nonzero result code -> error, U(0) sent, UDP 3 released.
    {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(&mut stream, &DEVICE_SETTING_WRITE_PREFIX).await;
            expect_exact(
                &mut stream,
                &encode_setting_write_record(DeviceSetting::HalfCutDepth, 2).unwrap(),
            )
            .await;
            stream
                .write_all(&cr_reply(DeviceSetting::HalfCutDepth, 3))
                .await
                .unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_END).await;
        });
        let udp_peer = spawn_standard_udp(udp, b"EPSON LW-Z5000", None);
        let err = write_setting_at_with_timeout(
            target,
            "LW-Z5000",
            DeviceSetting::HalfCutDepth,
            2,
            IO_TIMEOUT,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("拒绝写入"), "{err}");
        tcp_peer.await.unwrap();
        assert_eq!(udp_peer.await.unwrap(), [5, 1, 2, 1, 3]);
    }

    // 2. Read CF; corrupted checksum -> error, U(0) sent, UDP 3 released.
    {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(
                &mut stream,
                &encode_setting_read(DeviceSetting::HalfCutDepth),
            )
            .await;
            let mut bad = REAL_READ_HCD_1;
            bad[11] ^= 0x55;
            stream.write_all(&bad).await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_END).await;
        });
        let udp_peer = spawn_standard_udp(udp, b"EPSON LW-Z5000", None);
        let err = read_settings_at_with_timeout(target, "LW-Z5000", IO_TIMEOUT)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("响应校验失败"), "{err}");
        tcp_peer.await.unwrap();
        assert_eq!(udp_peer.await.unwrap(), [5, 1, 2, 1, 3]);
    }

    // 3. Read CF; mismatched item id (0x1009 returned for 0x1011) -> error, U(0) sent, UDP 3 released.
    {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(
                &mut stream,
                &encode_setting_read(DeviceSetting::HalfCutDepth),
            )
            .await;
            stream.write_all(&REAL_READ_PO_0).await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_END).await;
        });
        let udp_peer = spawn_standard_udp(udp, b"EPSON LW-Z5000", None);
        let err = read_settings_at_with_timeout(target, "LW-Z5000", IO_TIMEOUT)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("响应项不匹配"), "{err}");
        tcp_peer.await.unwrap();
        assert_eq!(udp_peer.await.unwrap(), [5, 1, 2, 1, 3]);
    }

    // 4. Write CR; mismatched item id -> error, U(0) sent, UDP 3 released.
    {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(&mut stream, &DEVICE_SETTING_WRITE_PREFIX).await;
            expect_exact(
                &mut stream,
                &encode_setting_write_record(DeviceSetting::HalfCutDepth, 1).unwrap(),
            )
            .await;
            stream.write_all(&REAL_WRITE_PO_OK).await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_END).await;
        });
        let udp_peer = spawn_standard_udp(udp, b"EPSON LW-Z5000", None);
        let err = write_setting_at_with_timeout(
            target,
            "LW-Z5000",
            DeviceSetting::HalfCutDepth,
            1,
            IO_TIMEOUT,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("响应项不匹配"), "{err}");
        tcp_peer.await.unwrap();
        assert_eq!(udp_peer.await.unwrap(), [5, 1, 2, 1, 3]);
    }
}

#[tokio::test]
async fn busy_error_or_refused_ownership_aborts_before_tcp() {
    struct BusyCase {
        label: &'static str,
        status: [u8; 78],
        reserve_reply: Option<[u8; 3]>,
        expected_text: &'static str,
    }
    let cases = [
        BusyCase {
            label: "busy ST=2",
            status: status_payload(2, 0),
            reserve_reply: None,
            expected_text: "忙碌",
        },
        BusyCase {
            label: "error ER=1",
            status: {
                let mut s = status_payload(0, 0);
                s[2] = 1;
                s
            },
            reserve_reply: None,
            expected_text: "故障",
        },
        BusyCase {
            label: "retained ER2=1",
            status: {
                let mut s = status_payload(0, 0);
                s[14] = 1;
                s
            },
            reserve_reply: None,
            expected_text: "未清除错误",
        },
        BusyCase {
            label: "ownership refused",
            status: status_payload(0, 0),
            reserve_reply: Some([0x02, 0x01, 0x00]),
            expected_text: "占用",
        },
    ];
    for BusyCase {
        label,
        status: status_bytes,
        reserve_reply,
        expected_text,
    } in cases
    {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let expect_cmds: Vec<u32> = if reserve_reply.is_some() {
            vec![5, 1, 2]
        } else {
            vec![5, 1]
        };
        let expected_len = expect_cmds.len();
        let server = tokio::spawn(async move {
            let mut commands = Vec::new();
            for _ in 0..expected_len {
                let mut packet = [0; 32];
                let (_, peer) = timeout(IO_TIMEOUT, udp.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                commands.push(command);
                let payload = match command {
                    5 => identity(b"EPSON LW-Z5000"),
                    1 => status_bytes.to_vec(),
                    2 => reserve_reply.unwrap().to_vec(),
                    _ => panic!("unexpected command {command}"),
                };
                udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            }
            assert_eq!(commands, expect_cmds, "{label}");
            let mut extra = [0; 32];
            assert!(
                timeout(Duration::from_millis(80), udp.recv_from(&mut extra))
                    .await
                    .is_err(),
                "{label}: no further UDP packets expected"
            );
        });
        let err = read_settings_at_with_timeout(target, "LW-Z5000", IO_TIMEOUT)
            .await
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::Device(_)) && err.to_string().contains(expected_text),
            "{label}: got {err}"
        );
        assert!(
            timeout(Duration::from_millis(80), tcp.accept())
                .await
                .is_err(),
            "{label}: TCP must not open"
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn tcp_disconnect_mid_session_and_timeout_still_release_ownership() {
    // 1. Peer closes TCP right after receiving f request during read.
    {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(
                &mut stream,
                &encode_setting_read(DeviceSetting::HalfCutDepth),
            )
            .await;
            drop(stream);
        });
        let udp_peer = spawn_standard_udp(udp, b"EPSON LW-Z5000", None);
        let err = read_settings_at_with_timeout(target, "LW-Z5000", IO_TIMEOUT)
            .await
            .unwrap_err();
        assert!(matches!(err, SettingsError::Device(_)), "{err}");
        tcp_peer.await.unwrap();
        let cmds = udp_peer.await.unwrap();
        assert_eq!(cmds.last(), Some(&3), "UDP 3 release required: {cmds:?}");
    }

    // 2. Peer stalls without sending a reply -> timeout triggers, U(0) and UDP 3 still execute.
    {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_START).await;
            expect_exact(
                &mut stream,
                &encode_setting_read(DeviceSetting::HalfCutDepth),
            )
            .await;
            // Do not reply to `f`; wait for `U(0)` after client times out.
            expect_exact(&mut stream, &DEVICE_SETTING_SESSION_END).await;
        });
        let udp_peer = spawn_standard_udp(udp, b"EPSON LW-Z5000", None);
        let err = read_settings_at_with_timeout(target, "LW-Z5000", Duration::from_millis(120))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("超时"), "{err}");
        tcp_peer.await.unwrap();
        assert_eq!(udp_peer.await.unwrap(), [5, 1, 2, 1, 3]);
    }
}

#[tokio::test]
async fn unsupported_models_and_out_of_range_values_are_rejected_without_network_io() {
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let target = udp.local_addr().unwrap();

    for model in ["LW-1000P", "OK1000P", "LW-PX800", "LW-Z9999"] {
        let err = read_settings_at_with_timeout(target, model, IO_TIMEOUT)
            .await
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::Unsupported(_)),
            "{model}: {err}"
        );
        let err = write_setting_at_with_timeout(
            target,
            model,
            DeviceSetting::HalfCutDepth,
            1,
            IO_TIMEOUT,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, SettingsError::Unsupported(_)),
            "{model}: {err}"
        );
    }
    for (setting, bad_value) in [
        (DeviceSetting::HalfCutDepth, 7_u8),
        (DeviceSetting::PowerOffTimer, 4_u8),
    ] {
        let err = write_setting_at_with_timeout(target, "LW-Z5000", setting, bad_value, IO_TIMEOUT)
            .await
            .unwrap_err();
        assert!(
            matches!(err, SettingsError::InvalidValue(_)),
            "{setting:?}={bad_value}: {err}"
        );
    }
    let err = write_settings_at_with_timeout(target, "LW-Z5000", &[], IO_TIMEOUT)
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::InvalidValue(_)), "{err}");

    let mut buf = [0; 32];
    assert!(
        timeout(Duration::from_millis(80), udp.recv_from(&mut buf))
            .await
            .is_err(),
        "rejected model or value must not send any UDP packet"
    );
}
