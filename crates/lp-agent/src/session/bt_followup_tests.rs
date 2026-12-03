//! Tests for Bluetooth Classic follow-up fixes:
//! - Bounded single RFCOMM security-mode fallback for renamed Brother devices.
//! - Epson Bluetooth Classic reachability verification with caching and cooldown.

use super::{
    EPSON_I_SINGLE, EPSON_Q_SINGLE, EPSON_SOFT_RESET_CMD, contains_subslice, make_bt_manager,
};
use crate::{
    bt::mock::{
        MockBtClassicBackend, MockBtDevice, epson_ascii_bdc_st_frame, epson_bdc_st2_78b_frame,
    },
    channel::ChannelError,
    usb::mock::{MockUsbBackend, brother_status_frame},
};
use lp_agent_proto::{
    DeviceProbeRequest, ErrorCode, IdentificationConfidence, RawStatusFormat, TransportKind,
};
use std::{sync::Arc, time::Duration};

#[tokio::test(start_paused = true)]
async fn bt_brother_renamed_devices_fall_back_rfcomm_security_once_and_respect_cap_and_cooldown() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());

    // 1. Renamed PT-P710BT (requires insecure_rfcomm = true) whose BT name no longer contains
    //    `PT-P710BT` -> first tries secure (false), gets ConnectRefused, retries ONCE with true,
    //    confirms PT-P710BT via ESC i S, and caches insecure_rfcomm = true for later probes.
    let mut renamed_p710 = MockBtDevice::new(
        [0x02, 0x00, 0x00, 0x71, 0xAA, 0x01],
        Some("PT-OfficeDesk"),
        true,
        true,
    );
    renamed_p710.required_insecure_rfcomm = Some(true);
    renamed_p710.push_read(brother_status_frame(0x76, 24, 0x01, 0x00, 0x00, 0, 0));
    let p710_key = bt.attach(renamed_p710);

    // 2. Renamed PT-P300BT named `Brother-Cube` (requires insecure_rfcomm = true) also succeeds
    //    on explicit probe before discovery has cached it.
    let mut renamed_p300 = MockBtDevice::new(
        [0x02, 0x00, 0x00, 0x30, 0xAA, 0x02],
        Some("Brother-Cube"),
        true,
        true,
    );
    renamed_p300.required_insecure_rfcomm = Some(true);
    renamed_p300.push_read(brother_status_frame(0x72, 12, 0x01, 0x00, 0x00, 0, 0));
    let p300_key = bt.attach(renamed_p300);

    // 3. Renamed PT-P910BT misleadingly named `PT-P710BT-legacy` (requires insecure_rfcomm = false)
    //    -> first tries insecure (true), gets ConnectRefused, retries ONCE with false, confirms
    //    PT-P910BT, and caches insecure_rfcomm = false.
    let mut misled_p910 = MockBtDevice::new(
        [0x02, 0x00, 0x00, 0x91, 0xAA, 0x03],
        Some("PT-P710BT-legacy"),
        true,
        true,
    );
    misled_p910.required_insecure_rfcomm = Some(false);
    misled_p910.push_read(brother_status_frame(0x78, 36, 0x01, 0x00, 0x00, 0, 0));
    let p910_key = bt.attach(misled_p910);

    // 4. Unconfirmed renamed Brother where BOTH security modes fail with PermissionDenied ->
    //    strictly capped at 2 attempts ([false, true]) then enters cooldown (0 connects on re-list).
    let mut auth_fail = MockBtDevice::new(
        [0x02, 0x00, 0x00, 0xEE, 0xAA, 0x04],
        Some("PT-AuthFail"),
        true,
        true,
    );
    auth_fail.connect_error = Some(ChannelError::PermissionDenied);
    let auth_fail_key = bt.attach(auth_fail);

    // 5. Powered-off renamed Brother failing with Detached or Timeout -> strictly 1 attempt only
    //    (NEVER retries opposite security mode) then enters cooldown.
    let mut off_detached = MockBtDevice::new(
        [0x02, 0x00, 0x00, 0xEE, 0xAA, 0x05],
        Some("PT-PowerOff1"),
        true,
        true,
    );
    off_detached.connect_error = Some(ChannelError::Detached);
    let off_detached_key = bt.attach(off_detached);

    let mut off_timeout = MockBtDevice::new(
        [0x02, 0x00, 0x00, 0xEE, 0xAA, 0x06],
        Some("PT-PowerOff2"),
        true,
        true,
    );
    off_timeout.connect_error = Some(ChannelError::Timeout);
    let off_timeout_key = bt.attach(off_timeout);

    let mgr = make_bt_manager(usb, bt.clone());

    // First probe renamed PT-P300BT directly before any `list_bt_devices()` call.
    let p300_probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: p300_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(p300_probe.ok);
    assert_eq!(p300_probe.model_hint.as_deref(), Some("PT-P300BT"));
    assert_eq!(p300_probe.status_format, Some(RawStatusFormat::Brother32b));
    let p300_modes: Vec<bool> = bt
        .connect_attempts(&p300_key)
        .into_iter()
        .map(|o| o.insecure_rfcomm)
        .collect();
    assert_eq!(p300_modes, vec![false, true]);

    // Now run discovery for all paired devices.
    let devices = mgr.list_bt_devices().await;
    let find = |k: &str| devices.iter().find(|d| d.summary.device_key == k).unwrap();

    // PT-P710BT confirmed after single fallback [false, true].
    assert_eq!(
        find(&p710_key).catalog_model.as_ref().unwrap().model,
        "PT-P710BT"
    );
    assert_eq!(
        find(&p710_key).confidence,
        IdentificationConfidence::Confirmed
    );
    assert!(find(&p710_key).online);
    assert!(find(&p710_key).insecure_rfcomm);
    assert_eq!(
        bt.connect_attempts(&p710_key)
            .into_iter()
            .map(|o| o.insecure_rfcomm)
            .collect::<Vec<_>>(),
        vec![false, true]
    );

    // PT-P300BT was already confirmed by probe -> discovery did 0 additional connects.
    assert_eq!(bt.total_connects(&p300_key), 2);
    assert_eq!(
        find(&p300_key).catalog_model.as_ref().unwrap().model,
        "PT-P300BT"
    );

    // Misled PT-P910BT confirmed after single fallback [true, false].
    assert_eq!(
        find(&p910_key).catalog_model.as_ref().unwrap().model,
        "PT-P910BT"
    );
    assert!(!find(&p910_key).insecure_rfcomm);
    assert_eq!(
        bt.connect_attempts(&p910_key)
            .into_iter()
            .map(|o| o.insecure_rfcomm)
            .collect::<Vec<_>>(),
        vec![true, false]
    );

    // Auth-failing device strictly capped at 2 attempts ([false, true]), reported Candidate offline.
    assert_eq!(
        bt.connect_attempts(&auth_fail_key)
            .into_iter()
            .map(|o| o.insecure_rfcomm)
            .collect::<Vec<_>>(),
        vec![false, true]
    );
    assert!(!find(&auth_fail_key).online);
    assert_eq!(
        find(&auth_fail_key).confidence,
        IdentificationConfidence::Candidate
    );

    // Powered-off devices (Detached / Timeout) strictly capped at 1 attempt (no fallback).
    assert_eq!(bt.total_connects(&off_detached_key), 1);
    assert_eq!(bt.total_connects(&off_timeout_key), 1);
    assert!(!find(&off_detached_key).online);
    assert!(!find(&off_timeout_key).online);

    // Immediate re-list respects cache & cooldown: ZERO extra connects on any device.
    let _again = mgr.list_bt_devices().await;
    assert_eq!(bt.total_connects(&p710_key), 2);
    assert_eq!(bt.total_connects(&p910_key), 2);
    assert_eq!(bt.total_connects(&auth_fail_key), 2);
    assert_eq!(bt.total_connects(&off_detached_key), 1);
    assert_eq!(bt.total_connects(&off_timeout_key), 1);

    // Subsequent probe on confirmed renamed PT-P710BT connects directly with insecure_rfcomm = true
    // (1 attempt, no fallback!).
    bt.push_read(
        &p710_key,
        brother_status_frame(0x76, 24, 0x01, 0x00, 0x00, 0, 0),
    );
    let probe2 = mgr
        .probe(&DeviceProbeRequest {
            device_key: p710_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe2.ok);
    assert_eq!(bt.total_connects(&p710_key), 3);
    assert!(bt.last_connect_opts(&p710_key).unwrap().insecure_rfcomm);

    // And subsequent probe on confirmed PT-P910BT connects directly with insecure_rfcomm = false.
    bt.push_read(
        &p910_key,
        brother_status_frame(0x78, 36, 0x01, 0x00, 0x00, 0, 0),
    );
    let probe3 = mgr
        .probe(&DeviceProbeRequest {
            device_key: p910_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe3.ok);
    assert_eq!(bt.total_connects(&p910_key), 3);
    assert!(!bt.last_connect_opts(&p910_key).unwrap().insecure_rfcomm);
}

#[tokio::test(start_paused = true)]
async fn bt_epson_powered_off_reports_offline_initially_respects_cooldown_and_recovers_when_powered_on()
 {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());

    // 1. Powered-off Epson LW-C410 (Detached on connect) -> Confirmed, online=false.
    let mut off_c410 = MockBtDevice::epson_lw_c410(11);
    off_c410.connect_error = Some(ChannelError::Detached);
    let off_c410_key = bt.attach(off_c410);

    // 2. Powered-off Epson LW-C610 (Timeout on connect) -> Confirmed, online=false.
    let mut off_c610 = MockBtDevice::epson_lw_c610(12);
    off_c610.connect_error = Some(ChannelError::Timeout);
    let off_c610_key = bt.attach(off_c610);

    // 3. Powered-on idle Epson LW-600P (OS connected=false) -> 1 read-only Q 00 00 check -> online=true.
    let mut on_lw600 = MockBtDevice::epson_lw_600p(13);
    on_lw600.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let on_lw600_key = bt.attach(on_lw600);

    // 4. Epson LW-C410 with active OS ACL link (connected=true) -> online=true with 0 RFCOMM connects.
    let mut os_conn_c410 = MockBtDevice::epson_lw_c410(14);
    os_conn_c410.summary.connected = true;
    let os_conn_key = bt.attach(os_conn_c410);

    let mgr = make_bt_manager(usb, bt.clone());

    // Initial enumeration: powered-off Epson devices MUST report online=false, NOT online=true.
    let first = mgr.list_bt_devices().await;
    let find = |list: &[crate::identify_bt::IdentifiedBtDevice], k: &str| {
        list.iter()
            .find(|d| d.summary.device_key == k)
            .unwrap()
            .clone()
    };

    let d_off_c410 = find(&first, &off_c410_key);
    assert_eq!(d_off_c410.confidence, IdentificationConfidence::Confirmed);
    assert!(!d_off_c410.online);
    assert_eq!(bt.total_connects(&off_c410_key), 1);
    assert!(bt.written_bytes(&off_c410_key).is_empty());

    let d_off_c610 = find(&first, &off_c610_key);
    assert_eq!(d_off_c610.confidence, IdentificationConfidence::Confirmed);
    assert!(!d_off_c610.online);
    assert_eq!(bt.total_connects(&off_c610_key), 1);
    assert!(bt.written_bytes(&off_c610_key).is_empty());

    let d_on_lw600 = find(&first, &on_lw600_key);
    assert_eq!(d_on_lw600.confidence, IdentificationConfidence::Confirmed);
    assert!(d_on_lw600.online);
    assert_eq!(bt.total_connects(&on_lw600_key), 1);
    let lw600_written = bt.written_bytes(&on_lw600_key);
    assert!(contains_subslice(&lw600_written, &EPSON_Q_SINGLE));
    assert!(!contains_subslice(&lw600_written, &EPSON_SOFT_RESET_CMD));

    let d_os_conn = find(&first, &os_conn_key);
    assert_eq!(d_os_conn.confidence, IdentificationConfidence::Confirmed);
    assert!(d_os_conn.online);
    assert_eq!(bt.total_connects(&os_conn_key), 0);

    // Immediate re-list respects EpsonReachable cache and UnavailableUntil cooldown (0 extra connects).
    let second = mgr.list_bt_devices().await;
    assert!(!find(&second, &off_c410_key).online);
    assert!(!find(&second, &off_c610_key).online);
    assert!(find(&second, &on_lw600_key).online);
    assert!(find(&second, &os_conn_key).online);
    assert_eq!(bt.total_connects(&off_c410_key), 1);
    assert_eq!(bt.total_connects(&off_c610_key), 1);
    assert_eq!(bt.total_connects(&on_lw600_key), 1);
    assert_eq!(bt.total_connects(&os_conn_key), 0);

    // Recovery path A: off_c410 powers on and explicit `probe` succeeds -> upgrades cache to online=true.
    bt.set_connect_error(&off_c410_key, None);
    bt.push_read(
        &off_c410_key,
        epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00),
    );
    let probe_c410 = mgr
        .probe(&DeviceProbeRequest {
            device_key: off_c410_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: Some("epson_labelworks".into()),
            model: Some("LW-C410".into()),
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe_c410.ok);
    assert_eq!(
        probe_c410.status_format,
        Some(RawStatusFormat::EpsonAsciiBdcSt)
    );
    let third = mgr.list_bt_devices().await;
    assert!(find(&third, &off_c410_key).online);
    // Discovery reused cached EpsonReachable without opening a new RFCOMM socket.
    assert_eq!(bt.total_connects(&off_c410_key), 2);

    // Recovery path B: off_c610 powers on and cooldown expires (50ms in fast_for_tests) ->
    // next `list_bt_devices()` verifies via I 00 00 and flips online=true.
    bt.set_connect_error(&off_c610_key, None);
    bt.push_read(
        &off_c610_key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 0, true),
    );
    tokio::time::advance(mgr.config().bt_probe_cooldown + Duration::from_millis(15)).await;
    let fourth = mgr.list_bt_devices().await;
    assert!(find(&fourth, &off_c610_key).online);
    assert_eq!(bt.total_connects(&off_c610_key), 2);
    let c610_written = bt.written_bytes(&off_c610_key);
    assert!(contains_subslice(&c610_written, &EPSON_I_SINGLE));
    assert!(!contains_subslice(&c610_written, &EPSON_SOFT_RESET_CMD));

    // Later power-off: on_lw600 fails an explicit probe with Detached -> cache flips to
    // UnavailableUntil so subsequent `list_bt_devices()` reports online=false with 0 extra connects.
    bt.set_connect_error(&on_lw600_key, Some(ChannelError::Detached));
    let failed_probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: on_lw600_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: Some("epson_labelworks".into()),
            model: Some("LW-600P".into()),
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(!failed_probe.ok);
    assert_eq!(failed_probe.error_code, Some(ErrorCode::DeviceDetached));
    let connects_after_fail = bt.total_connects(&on_lw600_key);
    let fifth = mgr.list_bt_devices().await;
    assert!(!find(&fifth, &on_lw600_key).online);
    assert_eq!(bt.total_connects(&on_lw600_key), connects_after_fail);

    // Every RFCOMM channel must be closed cleanly after discovery and probes.
    for key in [&off_c410_key, &off_c610_key, &on_lw600_key, &os_conn_key] {
        assert_eq!(bt.open_count(key), 0);
    }
}
