//! Mock Bluetooth Classic (SPP / RFCOMM) session tests covering Brother QL (`ql-g`),
//! QL2 (`ql2-bson` including DC1 media chip and cancel), TD / RJ (`brother_tdrj`), and
//! FBPL (`brother_fbpl` using `<ESC>!S` + `~!T` without ever sending `ESC i S`).

use super::*;
use lp_agent_proto::{
    BrotherFbplUsbPlan, BrotherQl2UsbPlan, BrotherQlUsbPlan, BrotherTdRjUsbPlan,
    DeviceCancelRequest, ExpectedBrotherQl2Media, ExpectedBrotherQlMedia, ExpectedBrotherTdRjMedia,
    QL2_DC1_CMD1, QL2_DC1_CMD2, QL2_MEDIA_CHIP_REQUEST, QL2_SERIES_CODE, ql2_cancel_command,
};

fn brother_32b_bt(
    series: u8,
    model_code: u8,
    width: u8,
    media_type: u8,
    length: u8,
    state_type: u8,
    phase_type: u8,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = series;
    f[4] = model_code;
    f[5] = 0x30;
    f[10] = width;
    f[11] = media_type;
    f[15] = 0x01; // Mode 9 flag on QL2
    f[17] = length;
    f[18] = state_type;
    f[19] = phase_type;
    f[25] = 0x01;
    f
}

fn fbpl_frame(b1: u8, b2: u8, b3: u8, b4: u8) -> Vec<u8> {
    vec![0x02, b1, b2, b3, b4, 0x03, 0x0D, 0x0A]
}

fn sample_ql2_dc1_frame() -> Vec<u8> {
    let mut frame = vec![QL2_DC1_CMD1, QL2_DC1_CMD2, 0x00, 0x05, 0x00];
    frame.extend_from_slice(&[0x05, 0x00, 0x00, 0x00, 0x00]);
    frame
}

#[tokio::test]
async fn bt_classic_ql_ql2_tdrj_and_fbpl_discovery_probe_print_and_cancel() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());

    // 1. QL-820NWB (`0x34 / 0x41`): discovery via ESC i S, then 1-page print over BT Classic.
    let mut ql = MockBtDevice::new(
        [0x02, 0, 0, 0x34, 0x41, 1],
        Some("QL-820NWB_001"),
        true,
        true,
    );
    let ql_ready = brother_32b_bt(0x34, 0x41, 62, 0x0A, 0, 0x00, 0x00);
    ql.push_read(ql_ready.clone()); // discovery
    ql.push_read(ql_ready.clone()); // pre-check
    ql.push_read(brother_32b_bt(0x34, 0x41, 62, 0x0A, 0, 0x06, 0x01)); // printing
    ql.push_read(brother_32b_bt(0x34, 0x41, 62, 0x0A, 0, 0x01, 0x00)); // completed
    ql.push_read(brother_32b_bt(0x34, 0x41, 62, 0x0A, 0, 0x06, 0x00)); // waiting
    let ql_key = bt.attach(ql);

    // 2. QL-2150NWB (`0x44 / 0x35`): discovery, probe with DC1 media chip, print, and cancel.
    let mut ql2 = MockBtDevice::new(
        [0x02, 0, 0, 0x44, 0x35, 2],
        Some("QL-2150NWB_002"),
        true,
        true,
    );
    let ql2_ready = brother_32b_bt(QL2_SERIES_CODE, 0x35, 62, 0x4A, 0, 0x00, 0x00);
    ql2.push_read(ql2_ready.clone()); // discovery
    ql2.push_read(ql2_ready.clone()); // probe ESC i S
    ql2.push_read(sample_ql2_dc1_frame()); // probe DC1 chip
    ql2.push_read(ql2_ready.clone()); // job pre-check
    ql2.push_read(brother_32b_bt(
        QL2_SERIES_CODE,
        0x35,
        62,
        0x4A,
        0,
        0x06,
        0x01,
    ));
    ql2.push_read(brother_32b_bt(
        QL2_SERIES_CODE,
        0x35,
        62,
        0x4A,
        0,
        0x01,
        0x00,
    ));
    ql2.push_read(brother_32b_bt(
        QL2_SERIES_CODE,
        0x35,
        62,
        0x4A,
        0,
        0x06,
        0x00,
    ));
    let ql2_key = bt.attach(ql2);

    // 3. RJ-4250WB (`0x37 / 0x44`): discovery + 1-page print + trailing mode restore.
    let mut rj = MockBtDevice::new(
        [0x02, 0, 0, 0x37, 0x44, 3],
        Some("RJ-4250WB_003"),
        true,
        true,
    );
    let rj_ready = brother_32b_bt(0x37, 0x44, 0, 0x00, 0, 0x00, 0x00);
    rj.push_read(rj_ready.clone()); // discovery
    rj.push_read(rj_ready.clone()); // job pre-check
    rj.push_read(brother_32b_bt(0x37, 0x44, 0, 0x00, 0, 0x06, 0x01));
    rj.push_read(brother_32b_bt(0x37, 0x44, 0, 0x00, 0, 0x01, 0x00));
    rj.push_read(brother_32b_bt(0x37, 0x44, 0, 0x00, 0, 0x06, 0x00));
    let rj_key = bt.attach(rj);

    // 4. RJ-2055WB (`brother_fbpl`): discovery via `<ESC>!S` + `~!T`, print + active->idle poll.
    let mut fbpl = MockBtDevice::new(
        [0x02, 0, 0, 0x43, 0x01, 4],
        Some("RJ-2055WB_004"),
        true,
        true,
    );
    fbpl.push_read(fbpl_frame(0x40, 0x40, 0x40, 0x40)); // discovery <ESC>!S
    fbpl.push_read(b"RJ-2055WB\r\n".to_vec()); // discovery ~!T
    fbpl.push_read(fbpl_frame(0x40, 0x40, 0x40, 0x40)); // pre-check <ESC>!S
    fbpl.push_read(fbpl_frame(0x50, 0x40, 0x40, 0x40)); // active printing
    fbpl.push_read(fbpl_frame(0x40, 0x40, 0x40, 0x40)); // back to normal
    let fbpl_key = bt.attach(fbpl);

    let mgr = make_bt_manager(usb, bt.clone());
    let listed = mgr.list_bt_devices().await;
    assert_eq!(listed.len(), 4);
    let by_key = |k: &str| listed.iter().find(|d| d.summary.device_key == k).unwrap();
    assert_eq!(by_key(&ql_key).adapter, "brother_ql");
    assert_eq!(
        by_key(&ql_key).catalog_model.as_ref().unwrap().model,
        "QL-820NWB"
    );
    assert_eq!(by_key(&ql2_key).adapter, "brother_ql2");
    assert_eq!(
        by_key(&ql2_key).catalog_model.as_ref().unwrap().model,
        "QL-2150NWB"
    );
    assert_eq!(by_key(&rj_key).adapter, "brother_tdrj");
    assert_eq!(
        by_key(&rj_key).catalog_model.as_ref().unwrap().model,
        "RJ-4250WB"
    );
    assert_eq!(by_key(&fbpl_key).adapter, "brother_fbpl");
    assert_eq!(
        by_key(&fbpl_key).catalog_model.as_ref().unwrap().model,
        "RJ-2055WB"
    );

    // Verify FBPL NEVER received 32-byte `ESC i S` (`1B 69 53`).
    let fbpl_disc_writes = bt.written_bytes(&fbpl_key);
    assert!(!contains_subslice(&fbpl_disc_writes, &[0x1B, 0x69, 0x53]));
    assert!(contains_subslice(&fbpl_disc_writes, &[0x1B, 0x21, 0x53]));
    assert!(contains_subslice(&fbpl_disc_writes, b"~!T\r\n"));

    // Probe QL-2150NWB over BT Classic -> attaches DC1 media chip.
    let ql2_probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: ql2_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-2150NWB".into()),
            timeout_ms: Some(1_000),
            no_connect: false,
        })
        .await;
    assert!(ql2_probe.ok, "{ql2_probe:?}");
    assert_eq!(ql2_probe.model_hint.as_deref(), Some("QL-2150NWB"));
    assert!(ql2_probe.raw_media_chip_b64.is_some());
    assert!(contains_subslice(
        &bt.written_bytes(&ql2_key),
        &QL2_MEDIA_CHIP_REQUEST
    ));

    // Print QL-820NWB over BT Classic.
    let ql_payload = b"QL-BT-PAGE-1".to_vec();
    let ql_res = mgr
        .execute_job(
            &JobDispatch {
                job_id: "job-ql-bt".into(),
                device_key: ql_key.clone(),
                transport: TransportKind::BtClassic,
                adapter: "brother_ql".into(),
                model: "QL-820NWB".into(),
                payload_url: "/p".into(),
                payload_ticket: "t".into(),
                payload_sha256: sha256_hex(&ql_payload),
                payload_bytes: ql_payload.len(),
                total_pages: 1,
                expected_media: Some(ExpectedMedia::BrotherQl(ExpectedBrotherQlMedia {
                    series_code: 0x34,
                    model_code: 0x41,
                    media_type: 0x0A,
                    media_width_code: 62,
                    media_length_code: 0,
                    require_two_color_detected: false,
                })),
                transport_plan: TransportPlan::BrotherQlBtClassic(BrotherQlUsbPlan {
                    pages: vec![ByteRange {
                        offset: 0,
                        len: ql_payload.len(),
                    }],
                    chunk_size: 1_000,
                    send_auto_status_enable: false,
                    switch_to_mode_byte: None,
                    restore_mode_byte: None,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 1_000,
                    print_timeout_ms: 2_000,
                }),
            },
            &ql_payload,
            None,
        )
        .await;
    assert_eq!(ql_res.outcome, JobOutcome::Completed, "{ql_res:?}");

    // Print QL-2150NWB over BT Classic, then cancel over BT Classic.
    let ql2_payload = b"QL2-BT-PAGE-1".to_vec();
    let ql2_res = mgr
        .execute_job(
            &JobDispatch {
                job_id: "job-ql2-bt".into(),
                device_key: ql2_key.clone(),
                transport: TransportKind::BtClassic,
                adapter: "brother_ql2".into(),
                model: "QL-2150NWB".into(),
                payload_url: "/p".into(),
                payload_ticket: "t".into(),
                payload_sha256: sha256_hex(&ql2_payload),
                payload_bytes: ql2_payload.len(),
                total_pages: 1,
                expected_media: Some(ExpectedMedia::BrotherQl2(ExpectedBrotherQl2Media {
                    series_code: QL2_SERIES_CODE,
                    model_code: 0x35,
                    media_type: 0x4A,
                    media_width_code: 62,
                    media_length_code: 0,
                    require_two_color: false,
                    require_mode9: true,
                    expected_color_mode_code: Some(0x01),
                })),
                transport_plan: TransportPlan::BrotherQl2BtClassic(BrotherQl2UsbPlan {
                    pages: vec![ByteRange {
                        offset: 0,
                        len: ql2_payload.len(),
                    }],
                    chunk_size: 1_000,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 1_000,
                    write_timeout_ms: 2_000,
                    print_timeout_ms: 2_000,
                }),
            },
            &ql2_payload,
            None,
        )
        .await;
    assert_eq!(ql2_res.outcome, JobOutcome::Completed, "{ql2_res:?}");

    let cancel_res = mgr
        .cancel_device(&DeviceCancelRequest {
            device_key: ql2_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-2150NWB".into()),
            timeout_ms: Some(1_000),
        })
        .await;
    assert!(cancel_res.ok, "{cancel_res:?}");
    assert!(contains_subslice(
        &bt.written_bytes(&ql2_key),
        &ql2_cancel_command()
    ));

    // Print RJ-4250WB over BT Classic (with mode-restore trailer).
    let mut rj_payload = b"RJ-BT-PAGE-1".to_vec();
    let page_len = rj_payload.len();
    let trailer = [0x1B, 0x69, 0x61, 0xFF];
    rj_payload.extend_from_slice(&trailer);
    let rj_res = mgr
        .execute_job(
            &JobDispatch {
                job_id: "job-rj-bt".into(),
                device_key: rj_key.clone(),
                transport: TransportKind::BtClassic,
                adapter: "brother_tdrj".into(),
                model: "RJ-4250WB".into(),
                payload_url: "/p".into(),
                payload_ticket: "t".into(),
                payload_sha256: sha256_hex(&rj_payload),
                payload_bytes: rj_payload.len(),
                total_pages: 1,
                expected_media: Some(ExpectedMedia::BrotherTdRj(ExpectedBrotherTdRjMedia {
                    series_code: 0x37,
                    model_code: 0x44,
                })),
                transport_plan: TransportPlan::BrotherTdRjBtClassic(BrotherTdRjUsbPlan {
                    pages: vec![ByteRange {
                        offset: 0,
                        len: page_len,
                    }],
                    job_trailer: Some(ByteRange {
                        offset: page_len,
                        len: trailer.len(),
                    }),
                    chunk_size: 1_000,
                    send_auto_status_enable: false,
                    switch_to_mode_byte: None,
                    restore_mode_byte: None,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 1_000,
                    print_timeout_ms: 2_000,
                }),
            },
            &rj_payload,
            None,
        )
        .await;
    assert_eq!(rj_res.outcome, JobOutcome::Completed, "{rj_res:?}");
    assert!(contains_subslice(&bt.written_bytes(&rj_key), &trailer));

    // Print RJ-2055WB (FBPL) over BT Classic without ever sending `ESC i S`.
    let fbpl_payload = b"SIZE 50 mm, 30 mm\r\nCLS\r\nPRINT 1,1\r\n".to_vec();
    let fbpl_res = mgr
        .execute_job(
            &JobDispatch {
                job_id: "job-fbpl-bt".into(),
                device_key: fbpl_key.clone(),
                transport: TransportKind::BtClassic,
                adapter: "brother_fbpl".into(),
                model: "RJ-2055WB".into(),
                payload_url: "/p".into(),
                payload_ticket: "t".into(),
                payload_sha256: sha256_hex(&fbpl_payload),
                payload_bytes: fbpl_payload.len(),
                total_pages: 1,
                expected_media: None,
                transport_plan: TransportPlan::BrotherFbplBtClassic(BrotherFbplUsbPlan {
                    data: None,
                    chunk_size: 1_000,
                    verify_model_on_precheck: true,
                    status_timeout_ms: 1_000,
                    write_timeout_ms: 2_000,
                    completion_timeout_ms: 2_000,
                }),
            },
            &fbpl_payload,
            None,
        )
        .await;
    assert_eq!(fbpl_res.outcome, JobOutcome::Completed, "{fbpl_res:?}");
    let all_fbpl_writes = bt.written_bytes(&fbpl_key);
    assert!(!contains_subslice(&all_fbpl_writes, &[0x1B, 0x69, 0x53]));
    assert!(contains_subslice(&all_fbpl_writes, &fbpl_payload));
}
