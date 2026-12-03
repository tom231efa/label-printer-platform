use super::{
    BleBackend, BleError,
    brother_gatt::{
        BROTHER_WOR_ACK_ERR, BrotherBleChannel, BrotherBleGattConfig, brother_wor_burst_geometry,
        build_brother_wor_burst,
    },
    epson_dsps::{EpsonDspsChannel, EpsonDspsConfig, epson_dsps_att_payload_size},
    format_bt_address_u64,
    mock::{
        BROTHER_BLE_E1_READ, BROTHER_BLE_E2_WRITE, BROTHER_BLE_E3_WOR, BROTHER_BLE_E4_NOTIFY,
        BROTHER_BLE_SERVICE, EPSON_DSPS_FLOW, EPSON_DSPS_RX, EPSON_DSPS_SERVICE, EPSON_DSPS_TX,
        MockBleBackend, MockBleDevice, MockBleEvent, epson_ble_bdc_st2_36b,
    },
    parse_bt_address_u64,
};
use crate::{
    catalog::CatalogStore,
    channel::{ByteChannel, ChannelError},
    usb::mock::brother_status_frame,
};
use std::time::Duration;

fn brother_rule() -> lp_agent_proto::CatalogBleRule {
    CatalogStore::embedded()
        .current()
        .models
        .into_iter()
        .find(|m| m.model == "PT-P320BT")
        .and_then(|m| m.ble)
        .expect("embedded catalog must contain PT-P320BT BLE rule")
}

fn epson_rule(model: &str) -> lp_agent_proto::CatalogBleRule {
    CatalogStore::embedded()
        .current()
        .models
        .into_iter()
        .find(|m| m.model == model)
        .and_then(|m| m.ble)
        .expect("embedded catalog must contain Epson BLE rule")
}

#[test]
fn brother_wor_geometry_and_burst_header_match_official_spec() {
    assert_eq!(brother_wor_burst_geometry(512), (507, 4052));
    assert_eq!(brother_wor_burst_geometry(23), (18, 140));

    let payload = vec![0xAA; 1020];
    let (frame, mtu_count) = build_brother_wor_burst(&payload, 507);
    // (1020 + 4) = 1024 -> ceil(1024 / 507) = 3 packets.
    assert_eq!(mtu_count, 3);
    assert_eq!(&frame[0..4], &[0x06, 0xF0, 0x03, 0x00]);
    assert_eq!(&frame[4..], payload.as_slice());

    assert_eq!(epson_dsps_att_payload_size(247), 244);
    assert_eq!(epson_dsps_att_payload_size(23), 20);
    assert_eq!(
        format_bt_address_u64(parse_bt_address_u64("02:00:00:AA:BB:CC").unwrap()),
        "02:00:00:AA:BB:CC"
    );
}

#[tokio::test]
async fn brother_ble_handshake_order_wor_framing_and_e4_notify_read() {
    let backend = MockBleBackend::new();
    let mut dev = MockBleDevice::brother_pt_p320bt(1);
    // Simulate 2 transient connect failures -> must retry up to 3 attempts and succeed.
    dev.connect_failures_remaining = 2;
    let status_frame = brother_status_frame(0x83, 12, 1, 0x00, 0x00, 0, 0);
    dev.push_reply(status_frame.clone());
    let key = backend.attach(dev);

    let cfg = BrotherBleGattConfig::from_rule(&brother_rule()).fast_for_tests();
    let mut ch = BrotherBleChannel::open(&backend, &key, cfg).await.unwrap();
    assert_eq!(ch.negotiated_mtu(), 512);
    assert!(ch.uses_wor_e3());
    assert!(ch.uses_notify_e4());

    // Send ESC i S (<= 1024B) -> single E3 WOR burst + 06 F0 01 ACK -> E4 32B status reply.
    let written = ch
        .write(&[0x1B, 0x69, 0x53], Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(written, 3);
    let reply = ch.read(64, Duration::from_secs(2)).await.unwrap();
    assert_eq!(reply, status_frame);

    // Send > max_burst_payload (5000B > 4052B) -> splits into 2 E3 bursts, each ACKed.
    let big_payload = vec![0x5A; 5000];
    ch.write(&big_payload, Duration::from_secs(2))
        .await
        .unwrap();
    ch.close().await.unwrap();

    // Verify exact handshake sequence: 3x Connect -> MTU 512 -> Discover -> Enable E3 -> Enable E4
    // -> forcePairing 0x00 WWR on E2 -> E3 WOR writes -> Disable/Disconnect.
    let events = backend.events(&key);
    assert_eq!(events[0], MockBleEvent::Connect);
    assert_eq!(events[1], MockBleEvent::Connect);
    assert_eq!(events[2], MockBleEvent::Connect);
    assert_eq!(events[3], MockBleEvent::RequestMtu(512));
    assert_eq!(
        events[4],
        MockBleEvent::Discover(BROTHER_BLE_SERVICE.to_owned())
    );
    assert_eq!(
        events[5],
        MockBleEvent::EnableNotify(BROTHER_BLE_E3_WOR.to_owned())
    );
    assert_eq!(
        events[6],
        MockBleEvent::EnableNotify(BROTHER_BLE_E4_NOTIFY.to_owned())
    );
    assert_eq!(
        events[7],
        MockBleEvent::Write {
            char_uuid: BROTHER_BLE_E2_WRITE.to_owned(),
            with_response: true,
            len: 1,
            bytes: vec![0x00],
        }
    );

    let logical = backend.logical_written(&key);
    assert_eq!(&logical[..3], &[0x1B, 0x69, 0x53]);
    assert_eq!(&logical[3..], big_payload.as_slice());
}

#[tokio::test]
async fn brother_ble_falls_back_to_mtu23_e2_wwr_and_e1_poll_with_0x80_retry() {
    let backend = MockBleBackend::new();
    let mut dev = MockBleDevice::brother_pt_n25bt(2);
    dev.fail_mtu_request = true;
    dev.brother_has_e3 = false;
    dev.brother_has_e4 = false;
    dev.brother_e1_no_data_count = 2; // two 0x80 NO_DATA retries before valid 32B status
    let status = brother_status_frame(0x30, 12, 1, 0x00, 0x00, 0, 0);
    dev.push_reply(status.clone());
    let key = backend.attach(dev);

    let cfg = BrotherBleGattConfig::from_rule(&brother_rule()).fast_for_tests();
    let mut ch = BrotherBleChannel::open(&backend, &key, cfg).await.unwrap();
    assert_eq!(ch.negotiated_mtu(), 23);
    assert!(!ch.uses_wor_e3());
    assert!(!ch.uses_notify_e4());

    // Write 45 bytes -> must chunk by 20B on E2 with response (20 + 20 + 5).
    let data = vec![0x33; 45];
    ch.write(&data, Duration::from_secs(2)).await.unwrap();
    let got = ch.read(64, Duration::from_secs(2)).await.unwrap();
    assert_eq!(got, status);
    ch.close().await.unwrap();

    let events = backend.events(&key);
    // No forcePairing 0x00 write when E3 is absent; 3 WWR chunks on E2; 3 E1 reads (2x 0x80 + 1 ok).
    let e2_lens: Vec<usize> = events
        .iter()
        .filter_map(|e| match e {
            MockBleEvent::Write {
                char_uuid,
                with_response: true,
                len,
                ..
            } if char_uuid == BROTHER_BLE_E2_WRITE => Some(*len),
            _ => None,
        })
        .collect();
    assert_eq!(e2_lens, vec![20, 20, 5]);
    let e1_reads = events
        .iter()
        .filter(|e| matches!(e, MockBleEvent::Read(u) if u == BROTHER_BLE_E1_READ))
        .count();
    assert_eq!(e1_reads, 3);
}

#[tokio::test]
async fn brother_ble_handles_e3_nack_and_ack_timeout() {
    let backend = MockBleBackend::new();
    let mut dev_nack = MockBleDevice::brother_pt_p320bt(3);
    dev_nack.brother_e3_ack_code = Some(BROTHER_WOR_ACK_ERR);
    let key_nack = backend.attach(dev_nack);

    let cfg = BrotherBleGattConfig::from_rule(&brother_rule()).fast_for_tests();
    let mut ch = BrotherBleChannel::open(&backend, &key_nack, cfg.clone())
        .await
        .unwrap();
    let err = ch.write(b"abc", Duration::from_secs(1)).await.unwrap_err();
    assert!(matches!(err, ChannelError::Io(_)));
    ch.close().await.unwrap();

    let mut dev_to = MockBleDevice::brother_pt_p320bt(4);
    dev_to.brother_e3_ack_code = None;
    let key_to = backend.attach(dev_to);
    let mut ch2 = BrotherBleChannel::open(&backend, &key_to, cfg)
        .await
        .unwrap();
    let err2 = ch2.write(b"abc", Duration::from_secs(1)).await.unwrap_err();
    assert_eq!(err2, ChannelError::Timeout);
    ch2.close().await.unwrap();
}

#[tokio::test]
async fn epson_dsps_mtu247_flow_control_xoff_xon_and_36b_status() {
    let backend = MockBleBackend::new();
    let mut dev = MockBleDevice::epson_lw_c650(5);
    // Trigger XOFF after chunk #1 so chunk #2 must wait for XON + resume delay.
    dev.epson_xoff_after_chunks = Some(1);
    let frame36 = epson_ble_bdc_st2_36b(0, 0, 0, 5, 0, 1);
    dev.push_reply(frame36.clone());
    let key = backend.attach(dev);

    let cfg = EpsonDspsConfig::from_rule(&epson_rule("LW-C650"))
        .unwrap()
        .fast_for_tests();
    assert_eq!(cfg.mtu_request, 247);
    assert_eq!(cfg.speed_type, 1);
    let mut ch = EpsonDspsChannel::open(&backend, &key, cfg).await.unwrap();
    assert_eq!(ch.negotiated_mtu(), 247);

    // 500 bytes -> 244 + 244 + 12 = 3 ATT chunks; chunk 1 emits XOFF, chunk 2 waits for XON.
    let payload = vec![0x77; 500];
    ch.write(&payload, Duration::from_secs(2)).await.unwrap();
    assert!(!ch.is_flow_paused());

    // Send in-band `I 00 00` status query and verify 36B `@BDC ST2` arrives via RX Notify.
    let i_cmd = [0x1B, 0x7B, 0x05, 0x49, 0x00, 0x00, 0x49, 0x7D];
    ch.write(&i_cmd, Duration::from_secs(2)).await.unwrap();
    let reply = ch.read(64, Duration::from_secs(2)).await.unwrap();
    assert_eq!(reply, frame36);
    ch.close().await.unwrap();

    let events = backend.events(&key);
    assert_eq!(events[0], MockBleEvent::Connect);
    assert_eq!(events[1], MockBleEvent::RequestMtu(247));
    assert_eq!(
        events[2],
        MockBleEvent::Discover(EPSON_DSPS_SERVICE.to_owned())
    );
    assert_eq!(
        events[3],
        MockBleEvent::EnableNotify(EPSON_DSPS_FLOW.to_owned())
    );
    assert_eq!(
        events[4],
        MockBleEvent::EnableNotify(EPSON_DSPS_RX.to_owned())
    );
    let tx_lens: Vec<usize> = events
        .iter()
        .filter_map(|e| match e {
            MockBleEvent::Write {
                char_uuid,
                with_response: false,
                len,
                ..
            } if char_uuid == EPSON_DSPS_TX => Some(*len),
            _ => None,
        })
        .collect();
    assert_eq!(tx_lens, vec![244, 244, 12, 8]);
}

#[tokio::test]
async fn ble_backend_reports_and_enforces_max_concurrent_connections() {
    let backend = MockBleBackend::new();
    backend.set_max_concurrent(1);
    assert_eq!(backend.max_concurrent_connections(), 1);
    let k1 = backend.attach(MockBleDevice::brother_pt_p320bt(10));
    let k2 = backend.attach(MockBleDevice::epson_lw_c630(11));

    let mut c1 = backend
        .connect_gatt(&k1, Duration::from_secs(1))
        .await
        .unwrap();
    assert_eq!(backend.active_connections(), 1);
    let err = backend
        .connect_gatt(&k2, Duration::from_secs(1))
        .await
        .err()
        .expect("second connection should be rejected at concurrency cap");
    assert_eq!(err, BleError::Busy);
    c1.disconnect().await.unwrap();
    assert_eq!(backend.active_connections(), 0);
}
