use super::*;
use crate::protocol::epson::{parse_status, tests::status_payload};

#[test]
fn table_driven_epson_states_cover_every_documented_and_unknown_code() {
    type Mutate = fn(&mut [u8; 78]);
    let cases: &[(&str, Mutate, &str, &str, StatusSeverity, bool, bool)] = &[
        (
            "ST=0 ready",
            |_| {},
            "ready",
            "就绪",
            StatusSeverity::Ok,
            false,
            false,
        ),
        (
            "ST=1 feeding",
            |b| b[1] = 1,
            "busy",
            "进带中",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=2 printing",
            |b| b[1] = 2,
            "busy",
            "打印中",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=3 data sending",
            |b| b[1] = 3,
            "busy",
            "数据发送中",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=4 feeding end",
            |b| b[1] = 4,
            "busy",
            "进带结束",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=5 printing end",
            |b| b[1] = 5,
            "busy",
            "打印结束",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=6 busy group",
            |b| b[1] = 6,
            "busy",
            "设备忙碌",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=16 busy group",
            |b| b[1] = 16,
            "busy",
            "设备忙碌",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=19 busy group",
            |b| b[1] = 19,
            "busy",
            "设备忙碌",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=72 busy group",
            |b| b[1] = 72,
            "busy",
            "设备忙碌",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=75 busy group",
            |b| b[1] = 75,
            "busy",
            "设备忙碌",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "ST=32 waiting operation",
            |b| b[1] = 32,
            "stopped",
            "等待操作",
            StatusSeverity::Warn,
            true,
            false,
        ),
        (
            "ST=34 waiting operation",
            |b| b[1] = 34,
            "stopped",
            "等待操作",
            StatusSeverity::Warn,
            true,
            false,
        ),
        (
            "ST=99 unknown",
            |b| b[1] = 99,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "ER=33 CoverOpen",
            |b| b[2] = 33,
            "stopped",
            "舱盖未关",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "ER=17 unknown error",
            |b| b[2] = 17,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "ER2=33 retained CoverOpen",
            |b| b[14] = 33,
            "stopped",
            "保留错误：舱盖未关",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "ER2=66 retained TapeEnd",
            |b| b[14] = 66,
            "stopped",
            "保留错误：标签带已用完",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "WA=5 unknown warning",
            |b| b[29] = 5,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "TW=0 no tape",
            |b| b[3] = 0,
            "stopped",
            "未装标签带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "TW=0xFF unknown width",
            |b| b[3] = 0xff,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "TR=144 cleaning",
            |b| b[4] = 144,
            "stopped",
            "已装清洁带",
            StatusSeverity::Warn,
            true,
            false,
        ),
        (
            "BR=1 unsupported big roll stops",
            |b| b[33] = 1,
            "stopped",
            "不支持大卷耗材",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "reserved byte 65 nonzero",
            |b| b[65] = 1,
            "ready",
            "就绪",
            StatusSeverity::Warn,
            false,
            false,
        ),
    ];

    for &(name, mutate, category, label, severity, blocking, busy) in cases {
        let mut bytes = status_payload(0, 0);
        mutate(&mut bytes);
        let status = parse_status("LW-Z5000", &bytes).unwrap();
        let state = evaluate(&status);
        assert_eq!(state.category, category, "{name}");
        assert_eq!(state.label, label, "{name}");
        assert_eq!(state.severity, severity, "{name}");
        assert_eq!(state.blocking, blocking, "{name}");
        assert_eq!(state.recoverable_busy, busy, "{name}");
        assert!(
            state.label.chars().count() <= 20,
            "{name}: label too long: {}",
            state.label
        );
        assert_eq!(check_ready(&status).is_err(), blocking, "{name}");
    }

    // Supported LW-Z5000 die-cut big roll (TR=151, TW=50mm, BR=1, BTK=102) MUST be printable with zero warnings!
    let mut supported_br = status_payload(0, 0);
    supported_br[3] = 7; // 50mm
    supported_br[4] = 151; // die-cut big roll
    supported_br[20] = 0x10; // TS big-roll bit
    supported_br[33] = 1; // BR=1
    supported_br[59] = 0;
    supported_br[60] = 102; // BTK=102
    let supported_status = parse_status("LW-Z5000", &supported_br).unwrap();
    assert!(
        supported_status.warnings.is_empty(),
        "supported big roll must not emit unsupported warning: {:?}",
        supported_status.warnings
    );
    let supported_state = evaluate(&supported_status);
    assert_eq!(supported_state.category, "ready");
    assert!(!supported_state.blocking);
    assert!(
        supported_state.issues.is_empty(),
        "supported big roll must have no issues: {:?}",
        supported_state.issues
    );
    let opts =
        crate::protocol::epson::options::EpsonOptions::from_media(&supported_status).unwrap();
    assert!(opts.validate_media(&supported_status).is_ok());

    // Unsupported non-die-cut big roll (BR=1, TR=0) MUST block with media_mismatch (matching validate_media).
    let mut br_bytes = status_payload(0, 0);
    br_bytes[20] = 0x10;
    br_bytes[33] = 1;
    let br_status = parse_status("LW-Z5000", &br_bytes).unwrap();
    let br_state = evaluate(&br_status);
    assert!(br_state.blocking);
    assert_eq!(br_state.category, "stopped");
    assert_eq!(br_state.label, "不支持大卷耗材");
    assert_eq!(
        br_state.issues[0].category.as_deref(),
        Some("media_mismatch")
    );
    assert!(
        crate::protocol::epson::options::EpsonOptions::default()
            .validate_media(&br_status)
            .is_err()
    );

    // Unknown TR is rejected by print validation and MUST also block with media_mismatch (not device_advisory).
    let mut unk_tr_bytes = status_payload(0, 0);
    unk_tr_bytes[4] = 200;
    let unk_tr_status = parse_status("LW-Z5000", &unk_tr_bytes).unwrap();
    let unk_tr_state = evaluate(&unk_tr_status);
    assert!(unk_tr_state.blocking);
    assert_eq!(unk_tr_state.category, "stopped");
    assert_eq!(
        unk_tr_state.issues[0].category.as_deref(),
        Some("media_mismatch")
    );
    assert!(
        crate::protocol::epson::options::EpsonOptions::default()
            .validate_media(&unk_tr_status)
            .is_err()
    );
}

#[test]
fn every_documented_busy_st_code_is_classified_as_busy() {
    for code in [1, 2, 3, 4, 5, 6, 16, 17, 18, 19, 72, 73, 74, 75] {
        let status = parse_status("LW-Z5000", &status_payload(code, 0)).unwrap();
        let state = evaluate(&status);
        assert_eq!(state.category, "busy", "ST={code}");
        assert!(state.recoverable_busy, "ST={code}");
        assert!(state.blocking, "ST={code}");
    }
}

#[tokio::test]
async fn epson_mid_print_cover_open_and_cassette_removed_report_confirmed_pages_and_release_ownership()
 {
    use crate::protocol::{
        device_state::PrintFailure,
        epson::{
            options::EpsonOptions,
            print_pages_at,
            tests::{bind_tcp_udp_pair, png, reply},
        },
    };
    use tokio::{
        io::AsyncReadExt,
        time::{Duration, timeout},
    };

    let identity = || {
        let mut info = vec![0u8; 64];
        info[..14].copy_from_slice(b"EPSON LW-Z5000");
        info
    };
    for (label, fault_fn, expected_msg) in [
        (
            "cover open ER=33",
            (|b: &mut [u8; 78]| {
                b[1] = 0;
                b[2] = 33;
            }) as fn(&mut [u8; 78]),
            "舱盖未关",
        ),
        (
            "cassette removed TW=0",
            (|b: &mut [u8; 78]| {
                b[1] = 0;
                b[3] = 0;
            }) as fn(&mut [u8; 78]),
            "未装标签带",
        ),
    ] {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let page = png(16, 240, &[]);
        let tcp_peer = tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            let mut buf = Vec::new();
            let _ = stream.read_to_end(&mut buf).await;
        });
        let udp_peer = tokio::spawn(async move {
            let mut statuses = 0;
            let mut released = false;
            loop {
                let mut packet = [0u8; 32];
                let (_, peer) = timeout(Duration::from_secs(3), udp.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let cmd = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                let payload = match cmd {
                    5 => identity(),
                    2 | 4 => vec![3, 0, 0],
                    3 => {
                        released = true;
                        vec![3, 0, 0]
                    }
                    0x101 => vec![],
                    0x100 => vec![0x10],
                    1 => {
                        statuses += 1;
                        match statuses {
                            1..=3 => status_payload(0, 0),
                            4 => status_payload(2, 1), // Printing, 1 page confirmed completed
                            _ => {
                                let mut s = status_payload(0, 1);
                                fault_fn(&mut s);
                                s
                            }
                        }
                        .to_vec()
                    }
                    _ => panic!("unexpected UDP command {cmd}"),
                };
                udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
                if cmd == 3 {
                    break;
                }
            }
            assert!(
                released,
                "{label}: ownership UDP 3 must be released on mid-print error"
            );
        });

        let err = print_pages_at(
            target,
            "LW-Z5000",
            &[&page, &page, &page],
            24,
            1,
            &EpsonOptions::default(),
            None,
        )
        .await
        .unwrap_err();
        udp_peer.await.unwrap();
        tcp_peer.await.unwrap();
        let failure = PrintFailure::find(&err).expect("typed PrintFailure");
        match failure {
            PrintFailure::Uncertain {
                message,
                confirmed_pages,
                total_pages,
                observed,
                ..
            } => {
                assert!(message.contains(expected_msg), "{label}: got {message}");
                assert_eq!(*confirmed_pages, 1, "{label}");
                assert_eq!(*total_pages, 3, "{label}");
                assert_eq!(observed.as_ref().unwrap().status, "stopped", "{label}");
            }
            other => panic!("{label}: expected Uncertain, got {other:?}"),
        }
        assert!(err.to_string().contains("已完 1/3 张"), "{label}: {err}");
    }
}

#[tokio::test]
async fn epson_prestart_error_and_busy_do_not_open_tcp_and_classify_correctly() {
    use crate::protocol::{
        device_state::PrintFailure,
        epson::{
            options::EpsonOptions,
            print_pages_at,
            tests::{bind_tcp_udp_pair, png, reply},
        },
    };
    use tokio::time::{Duration, timeout};

    let identity = || {
        let mut info = vec![0u8; 64];
        info[..14].copy_from_slice(b"EPSON LW-Z5000");
        info
    };
    let page = png(16, 240, &[]);
    for (label, status_bytes, expect_busy, expected_msg) in [
        (
            "prestart cover open",
            {
                let mut b = status_payload(0, 0);
                b[2] = 33;
                b
            },
            false,
            "舱盖未关",
        ),
        (
            "prestart busy printing",
            status_payload(2, 0),
            true,
            "打印中",
        ),
    ] {
        let (tcp, udp, target) = bind_tcp_udp_pair().await;
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let mut packet = [0u8; 32];
                let (_, peer) = timeout(Duration::from_secs(3), udp.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let cmd = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                let payload = if cmd == 5 {
                    identity()
                } else {
                    status_bytes.to_vec()
                };
                udp.send_to(&reply(&packet, &payload), peer).await.unwrap();
            }
        });
        let err = print_pages_at(
            target,
            "LW-Z5000",
            &[&page],
            24,
            1,
            &EpsonOptions::default(),
            None,
        )
        .await
        .unwrap_err();
        server.await.unwrap();
        assert!(
            timeout(Duration::from_millis(80), tcp.accept())
                .await
                .is_err(),
            "{label}: TCP must not open on pre-start block"
        );
        match PrintFailure::find(&err).expect("typed PrintFailure") {
            PrintFailure::PreStart { message, busy, .. } => {
                assert_eq!(*busy, expect_busy, "{label}");
                assert!(message.contains(expected_msg), "{label}: got {message}");
            }
            other => panic!("{label}: expected PreStart, got {other:?}"),
        }
    }
}

#[test]
fn every_sdk_device_error_has_a_short_name_and_an_instruction() {
    // The documented Epson device error codes that a status byte can carry.
    let documented: [u8; 30] = [
        0x01, 0x06, 0x15, 0x20, 0x21, 0x22, 0x23, 0x24, 0x30, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45,
        0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5c, 0x5d, 0x5e, 0x5f, 0x60,
    ];
    assert_eq!(ER_TABLE.len(), documented.len());
    for code in documented {
        let rule = lookup_er(code).unwrap_or_else(|| panic!("no rule for {code:#04x}"));
        assert!(!rule.official_name.is_empty(), "{code:#04x}");
        assert!(
            (2..=20).contains(&rule.label.chars().count()),
            "{code:#04x}"
        );
        assert!(!rule.action.is_empty(), "{code:#04x}");
    }
    assert_eq!(lookup_er(0x42).unwrap().label, "标签带已用完");
    assert_eq!(lookup_er(0x5e).unwrap().category, "winder_remove");
    assert_eq!(lookup_er(0x5f).unwrap().category, "winder_install");
    assert_eq!(lookup_er(0x5d).unwrap().category, "power_supply_error");
    assert_eq!(lookup_er(0x20).unwrap().category, "device_canceled");
    assert!(lookup_er(0x02).is_none() && lookup_er(0x61).is_none());
    let mut unknown = status_payload(0, 0);
    unknown[2] = 0x77;
    let st = evaluate(&parse_status("LW-Z5000", &unknown).unwrap());
    assert_eq!(st.label, "未知状态");
    assert!(!st.label.contains("代码"));
    assert_eq!(st.issues[0].category.as_deref(), Some("unknown_state"));
}
