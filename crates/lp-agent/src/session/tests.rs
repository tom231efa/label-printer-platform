use super::*;
use crate::usb::{
    ControlRequest, UsbHotplugEvent,
    mock::{
        BulkReadStep, BulkWriteRule, ControlStep, MockUsbBackend, MockUsbDevice,
        brother_status_frame, epson_status_8b, epson_status_78b,
    },
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherUsbPlan, ByteRange, DeviceSettingsOp, EpsonCompletionMode,
    EpsonEp0Recipient, EpsonGroupPlan, EpsonUsbPlan, ExpectedBrotherMedia, ExpectedEpsonMedia,
    ExpectedMedia, JobPhase, RawStatusFormat, SettingChange,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn make_manager(backend: Arc<MockUsbBackend>) -> DeviceManager {
    DeviceManager::new(
        backend,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
}

fn brother_dispatch(
    job_id: &str,
    device_key: &str,
    payload: &[u8],
    pages: Vec<ByteRange>,
    expected: Option<ExpectedBrotherMedia>,
) -> JobDispatch {
    let total_pages = pages.len();
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "https://labels.example.test/api/agent/jobs/1/payload".into(),
        payload_ticket: "ticket-1".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages,
        expected_media: expected.map(ExpectedMedia::Brother),
        transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages,
            chunk_size: 16,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 250,
            print_timeout_ms: 400,
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn epson_dispatch(
    job_id: &str,
    device_key: &str,
    model: &str,
    payload: &[u8],
    groups: Vec<EpsonGroupPlan>,
    status_length: u8,
    use_ownership_lock: bool,
    completion_mode: EpsonCompletionMode,
) -> JobDispatch {
    let total_pages = groups.iter().map(|g| usize::from(g.expected_pages)).sum();
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        adapter: "epson_labelworks".into(),
        model: model.into(),
        payload_url: "https://labels.example.test/api/agent/jobs/2/payload".into(),
        payload_ticket: "ticket-2".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages,
        expected_media: Some(ExpectedMedia::Epson(ExpectedEpsonMedia {
            media_width_code: 5,
            media_type: 0,
            raw_fields: BTreeMap::new(),
        })),
        transport_plan: TransportPlan::EpsonUsb(EpsonUsbPlan {
            groups,
            chunk_size: 16,
            status_length,
            use_ownership_lock,
            completion_mode,
            ep0_recipient: None,
            port_ready_timeout_ms: 250,
            completion_timeout_ms: 500,
        }),
    }
}

#[tokio::test]
async fn brother_probe_handles_split_sticky_stale_and_timeout_backlog() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = MockUsbDevice::brother_pt_p950nw("SIM-B01");
    let key = dev.summary.device_key.clone();

    // Queue a stale packet already in FIFO + a leftover 0x06 phase frame + a split fresh 0x00 frame.
    let stale_old = brother_status_frame(0x70, 12, 0x01, 0x00, 0x00, 0, 0);
    let leftover_phase = brother_status_frame(0x70, 12, 0x01, 0x06, 0x00, 0, 0);
    let fresh_24 = brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0);
    dev.push_stale_bulk_read(stale_old);
    // Sticky/coalesced: leftover 0x06 + first 10 bytes of fresh frame, then remaining 22 bytes.
    let mut sticky = leftover_phase;
    sticky.extend_from_slice(&fresh_24[..10]);
    dev.push_bulk_read(sticky);
    dev.push_bulk_read(fresh_24[10..].to_vec());
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let req = DeviceProbeRequest {
        device_key: key.clone(),
        transport: TransportKind::Usb,
        adapter: Some("brother_raster".into()),
        model: None,
        timeout_ms: Some(250),
        no_connect: false,
    };
    let res = mgr.probe(&req).await;
    assert!(res.ok, "{res:?}");
    assert_eq!(res.status_format, Some(RawStatusFormat::Brother32b));
    assert_eq!(res.model_hint.as_deref(), Some("PT-P950NW"));
    assert_eq!(
        res.raw_status_b64.as_deref(),
        Some(encode_b64(&fresh_24).as_str())
    );

    // Verify timeout increments unanswered counter and next probe drains backlogged burst keeping newest.
    backend.with_device(&key, |d| {
        d.push_bulk_read_step(BulkReadStep::Timeout);
    });
    let timed_out = mgr.probe(&req).await;
    assert!(!timed_out.ok);
    assert_eq!(timed_out.error_code, Some(ErrorCode::DeviceTimeout));

    let backlog_stale = brother_status_frame(0x70, 18, 0x01, 0x00, 0x00, 0, 0);
    let fresh_36 = brother_status_frame(0x70, 36, 0x01, 0x00, 0x00, 0, 0);
    let mut burst = backlog_stale;
    burst.extend_from_slice(&fresh_36);
    backend.with_device(&key, |d| {
        d.push_bulk_read(burst);
    });
    let recovered = mgr.probe(&req).await;
    assert!(recovered.ok);
    assert_eq!(
        recovered.raw_status_b64.as_deref(),
        Some(encode_b64(&fresh_36).as_str())
    );
}

#[tokio::test]
async fn epson_probe_supports_configurable_ep0_recipient_and_layouts() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut z5000 = MockUsbDevice::epson_lw_z5000("SIM-E01");
    let z5000_key = z5000.summary.device_key.clone();
    z5000.expected_ep0_recipient = Some(EpsonEp0Recipient::Device);
    backend.attach(z5000);

    let lw700 = MockUsbDevice::epson_lw_700("SIM-E02");
    let lw700_key = lw700.summary.device_key.clone();
    backend.attach(lw700);

    // Default Interface (0xC1) hits STALL when device only accepts Device (0xC0).
    let mgr_iface = make_manager(backend.clone());
    let stall_res = mgr_iface
        .probe(&DeviceProbeRequest {
            device_key: z5000_key.clone(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(!stall_res.ok);
    assert_eq!(stall_res.error_code, Some(ErrorCode::DeviceIoError));

    // Configuring Device (0xC0) succeeds on z5000.
    let mut cfg_dev = SessionConfig::fast_for_tests();
    cfg_dev.default_ep0_recipient = EpsonEp0Recipient::Device;
    let mgr_dev = DeviceManager::new(
        backend.clone(),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        cfg_dev,
    );
    let ok_z5000 = mgr_dev
        .probe(&DeviceProbeRequest {
            device_key: z5000_key,
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(ok_z5000.ok);
    assert_eq!(
        ok_z5000.status_format,
        Some(RawStatusFormat::EpsonBinary78b)
    );
    assert_eq!(ok_z5000.model_hint.as_deref(), Some("LW-Z5000"));

    // 8-byte LW-700 returns EpsonBinary8b.
    let ok_lw700 = mgr_iface
        .probe(&DeviceProbeRequest {
            device_key: lw700_key,
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(ok_lw700.ok);
    assert_eq!(ok_lw700.status_format, Some(RawStatusFormat::EpsonBinary8b));
    assert_eq!(ok_lw700.model_hint.as_deref(), Some("LW-700"));
}

#[tokio::test(start_paused = true)]
async fn brother_job_two_pages_completes_rejects_concurrent_probe_and_blocks_replay() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = MockUsbDevice::brother_pt_p950nw("SIM-B02");
    let key = dev.summary.device_key.clone();

    let pre = brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0);
    let p_printing = brother_status_frame(0x70, 24, 0x01, 0x06, 0x01, 0, 0);
    let p_cooling = {
        let mut f = brother_status_frame(0x70, 24, 0x01, 0x05, 0x01, 0, 0);
        f[22] = 0x03;
        f
    };
    let p_done = brother_status_frame(0x70, 24, 0x01, 0x01, 0x01, 0, 0);
    let p_wait = brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0);

    dev.push_bulk_read(pre);
    // Page 1 notifications (delayed slightly so concurrent probe runs mid-print).
    dev.push_bulk_read_step(BulkReadStep::Bytes {
        data: p_printing.clone(),
        delay: Duration::from_millis(60),
    });
    dev.push_bulk_read(p_cooling);
    // Coalesce completed + waiting into one 64B transfer.
    let mut coalesced = p_done.clone();
    coalesced.extend_from_slice(&p_wait);
    dev.push_bulk_read(coalesced.clone());
    // Page 2 notifications.
    dev.push_bulk_read(p_printing);
    dev.push_bulk_read(coalesced);
    // Simulate a partial short write (4 bytes) before accepting the rest.
    dev.push_bulk_write_rule(BulkWriteRule::Accept {
        delay: Duration::ZERO,
    }); // ESC i S
    dev.push_bulk_write_rule(BulkWriteRule::Short { max_bytes: 4 });
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let payload = b"PAGE1-RASTER-DATA---PAGE2-RASTER-DATA---".to_vec();
    let mut dispatch = brother_dispatch(
        "job-b-ok",
        &key,
        &payload,
        vec![
            ByteRange { offset: 0, len: 20 },
            ByteRange {
                offset: 20,
                len: 20,
            },
        ],
        Some(ExpectedBrotherMedia {
            model_code: 0x70,
            media_type: 0x01,
            media_width_code: 24,
            media_length_mm: 0,
            tape_color: 0x01,
            text_color: 0x08,
        }),
    );
    if let TransportPlan::BrotherUsb(ref mut plan) = dispatch.transport_plan {
        plan.send_auto_status_enable = true;
        plan.switch_to_mode_byte = Some(0x01);
        plan.restore_mode_byte = Some(0xFF);
    }

    let (ptx, mut prx) = mpsc::unbounded_channel();
    let mgr_probe = mgr.clone();
    let key_probe = key.clone();
    let probe_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        mgr_probe
            .probe(&DeviceProbeRequest {
                device_key: key_probe,
                transport: TransportKind::Usb,
                adapter: None,
                model: None,
                timeout_ms: Some(200),
                no_connect: false,
            })
            .await
    });

    let result = mgr.execute_job(&dispatch, &payload, Some(ptx)).await;
    let concurrent_probe = probe_task.await.unwrap();

    assert!(!concurrent_probe.ok);
    assert_eq!(
        concurrent_probe.error_code,
        Some(ErrorCode::DeviceBusyPrinting)
    );

    assert_eq!(result.outcome, JobOutcome::Completed, "{result:?}");
    assert_eq!(result.confirmed_pages, 2);
    assert_eq!(result.transmitted_pages, Some(2));
    assert!(mgr.journal().has_started("job-b-ok"));

    let mut phases = Vec::new();
    while let Ok(p) = prx.try_recv() {
        phases.push((p.phase, p.confirmed_pages, p.transmitted_pages));
    }
    assert!(phases.contains(&(JobPhase::PreCheckPassed, 0, 0)));
    assert!(phases.contains(&(JobPhase::WritingStarted, 0, 1)));
    assert!(phases.contains(&(JobPhase::WaitingHardware, 0, 1)));
    assert!(phases.contains(&(JobPhase::PageConfirmed, 1, 1)));
    assert!(phases.contains(&(JobPhase::PageConfirmed, 2, 2)));

    // Verify mode switch, ESC i ! 00, pages, and restore ESC i a FF were all written cleanly.
    let written = backend.written_bytes(&key);
    assert!(written.starts_with(&[
        0x1B, 0x69, 0x53, 0x1B, 0x69, 0x61, 0x01, 0x1B, 0x69, 0x21, 0x00
    ]));
    assert!(written.ends_with(&[0x1B, 0x69, 0x61, 0xFF]));

    // Replaying the same job_id locally must be refused by the write journal.
    let replay = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(replay.outcome, JobOutcome::PreStartFailed);
    assert_eq!(replay.error_code, Some(ErrorCode::InvalidRequest));
}

#[tokio::test]
async fn brother_job_pre_start_and_mid_print_error_and_detach_paths() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = MockUsbDevice::brother_pt_p950nw("SIM-B03");
    let key = dev.summary.device_key.clone();

    // 1. Pre-start media mismatch writes ZERO print bytes and does NOT touch write journal.
    dev.push_bulk_read(brother_status_frame(0x70, 12, 0x01, 0x00, 0x00, 0, 0));
    backend.attach(dev);
    let mgr = make_manager(backend.clone());

    let payload = b"P1---P2---P3---".to_vec();
    let dispatch_pre = brother_dispatch(
        "job-b-pre",
        &key,
        &payload,
        vec![
            ByteRange { offset: 0, len: 5 },
            ByteRange { offset: 5, len: 5 },
            ByteRange { offset: 10, len: 5 },
        ],
        Some(ExpectedBrotherMedia {
            model_code: 0x70,
            media_type: 0x01,
            media_width_code: 24,
            media_length_mm: 0,
            tape_color: 0x01,
            text_color: 0x08,
        }),
    );
    let pre_res = mgr.execute_job(&dispatch_pre, &payload, None).await;
    assert_eq!(pre_res.outcome, JobOutcome::PreStartFailed);
    assert_eq!(pre_res.error_code, Some(ErrorCode::MediaChanged));
    assert!(!mgr.journal().has_started("job-b-pre"));
    assert_eq!(backend.written_bytes(&key), vec![0x1B, 0x69, 0x53]);

    // 2. Mid-print error on page 2 stops before page 3 and reports confirmed=1, transmitted=2.
    backend.with_device(&key, |d| {
        d.written_chunks.clear();
        d.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
        d.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x01, 0, 0));
        d.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x01, 0x01, 0, 0));
        d.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0));
        // Page 2 fails with cover open (error_2 = 0x10, state_type = 0x02).
        d.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x02, 0x01, 0, 0x10));
    });
    let dispatch_mid = brother_dispatch(
        "job-b-mid",
        &key,
        &payload,
        vec![
            ByteRange { offset: 0, len: 5 },
            ByteRange { offset: 5, len: 5 },
            ByteRange { offset: 10, len: 5 },
        ],
        None,
    );
    let mid_res = mgr.execute_job(&dispatch_mid, &payload, None).await;
    assert_eq!(mid_res.outcome, JobOutcome::Uncertain);
    assert_eq!(mid_res.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(mid_res.confirmed_pages, 1);
    assert_eq!(mid_res.transmitted_pages, Some(2));
    // Verify page 3 bytes were NEVER sent!
    let written = backend.written_bytes(&key);
    assert!(written.windows(5).any(|w| w == b"P1---"));
    assert!(written.windows(5).any(|w| w == b"P2---"));
    assert!(!written.windows(5).any(|w| w == b"P3---"));

    // 3. Mid-print zero-byte short write -> Uncertain.
    backend.with_device(&key, |d| {
        d.written_chunks.clear();
        d.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
        d.push_bulk_write_rule(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        }); // ESC i S
        d.push_bulk_write_rule(BulkWriteRule::Short { max_bytes: 0 });
    });
    let dispatch_short = brother_dispatch(
        "job-b-short",
        &key,
        &payload,
        vec![ByteRange { offset: 0, len: 5 }],
        None,
    );
    let short_res = mgr.execute_job(&dispatch_short, &payload, None).await;
    assert_eq!(short_res.outcome, JobOutcome::Uncertain);
    assert_eq!(short_res.confirmed_pages, 0);
    assert_eq!(short_res.transmitted_pages, Some(1));
}

#[tokio::test]
async fn epson_z5000_page_counter_and_lw700_motion_only_jobs() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut z5000 = MockUsbDevice::epson_lw_z5000("SIM-E10");
    let z5000_key = z5000.summary.device_key.clone();
    // Pre-check (baseline PP=5), post-reset (PP=5), group 1 resets PP->0 then moves->1->2 idle,
    // group 2 moves->3 idle.
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 5));
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 5));
    z5000.push_status_reply(epson_status_78b(2, 0, 5, 0, 0));
    z5000.push_status_reply(epson_status_78b(2, 0, 5, 0, 1));
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 2));
    z5000.push_status_reply(epson_status_78b(1, 0, 5, 0, 2));
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 3));
    backend.attach(z5000);

    let mut lw700 = MockUsbDevice::epson_lw_700("SIM-E11");
    let lw700_key = lw700.summary.device_key.clone();
    // 8B device STALLs on ownership requests if accidentally sent!
    lw700.ownership_replies.push_back(ControlStep::Stall);
    lw700.push_status_reply(epson_status_8b(0, 0, 5, 0));
    lw700.push_status_reply(epson_status_8b(0, 0, 5, 0));
    lw700.push_status_reply(epson_status_8b(2, 0, 5, 0));
    lw700.push_status_reply(epson_status_8b(0, 0, 5, 0));
    backend.attach(lw700);

    let mgr = make_manager(backend.clone());
    let payload_z = b"GROUP1-DATA-GROUP2".to_vec();
    let disp_z = epson_dispatch(
        "job-e-z5000",
        &z5000_key,
        "LW-Z5000",
        &payload_z,
        vec![
            EpsonGroupPlan {
                offset: 0,
                len: 12,
                expected_pages: 2,
            },
            EpsonGroupPlan {
                offset: 12,
                len: 6,
                expected_pages: 1,
            },
        ],
        78,
        true,
        EpsonCompletionMode::PageCounter,
    );
    let res_z = mgr.execute_job(&disp_z, &payload_z, None).await;
    assert_eq!(res_z.outcome, JobOutcome::Completed, "{res_z:?}");
    assert_eq!(res_z.confirmed_pages, 3);
    assert_eq!(res_z.transmitted_pages, Some(3));
    backend.with_device(&z5000_key, |d| {
        assert!(!d.ownership_held);
        assert_eq!(d.ownership_released_count, 1);
        assert!(
            d.observed_controls
                .iter()
                .any(|c| matches!(c, ControlRequest::EpsonVendorGet { request: 0x02, .. }))
        );
        assert!(
            d.observed_controls
                .iter()
                .any(|c| matches!(c, ControlRequest::EpsonVendorGet { request: 0x04, .. }))
        );
        assert!(
            d.observed_controls
                .iter()
                .any(|c| matches!(c, ControlRequest::EpsonVendorGet { request: 0x03, .. }))
        );
    });

    // LW-700 8-byte motion-only job must NEVER send 0x02/0x03/0x04.
    let payload_700 = b"LW700-RASTER".to_vec();
    let disp_700 = epson_dispatch(
        "job-e-700",
        &lw700_key,
        "LW-700",
        &payload_700,
        vec![EpsonGroupPlan {
            offset: 0,
            len: payload_700.len(),
            expected_pages: 1,
        }],
        8,
        false,
        EpsonCompletionMode::StatusMotionOnly,
    );
    let res_700 = mgr.execute_job(&disp_700, &payload_700, None).await;
    assert_eq!(res_700.outcome, JobOutcome::Completed, "{res_700:?}");
    backend.with_device(&lw700_key, |d| {
        assert!(!d.observed_controls.iter().any(|c| matches!(
            c,
            ControlRequest::EpsonVendorGet {
                request: 0x02..=0x04,
                ..
            }
        )));
    });
}

#[tokio::test]
async fn epson_mid_print_error_releases_ownership_and_reports_partial_confirmed() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut z5000 = MockUsbDevice::epson_lw_z5000("SIM-E12");
    let key = z5000.summary.device_key.clone();
    // Pre-check + post-reset
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
    // Group (2 pages): 1 page finishes, then tape-end error ER=0x06 with TW=0.
    z5000.push_status_reply(epson_status_78b(2, 0, 5, 0, 1));
    z5000.push_status_reply(epson_status_78b(0, 0x06, 0, 0, 1));
    backend.attach(z5000);

    let mgr = make_manager(backend.clone());
    let payload = b"EPSON-TWO-PAGE-GROUP".to_vec();
    let disp = epson_dispatch(
        "job-e-err",
        &key,
        "LW-Z5000",
        &payload,
        vec![EpsonGroupPlan {
            offset: 0,
            len: payload.len(),
            expected_pages: 2,
        }],
        78,
        true,
        EpsonCompletionMode::PageCounter,
    );
    let res = mgr.execute_job(&disp, &payload, None).await;
    assert_eq!(res.outcome, JobOutcome::Uncertain);
    assert_eq!(res.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(res.confirmed_pages, 1);
    assert_eq!(res.transmitted_pages, Some(2));
    backend.with_device(&key, |d| {
        assert!(!d.ownership_held);
        assert_eq!(d.ownership_released_count, 1);
    });
}

#[tokio::test]
async fn epson_tape_feed_and_device_settings_and_editor_lite_and_hotplug() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut rx = backend.subscribe_hotplug().unwrap();

    // 1. Epson tape feed & cut-prohibition check.
    let mut z5000 = MockUsbDevice::epson_lw_z5000("SIM-E20");
    let z_key = z5000.summary.device_key.clone();
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
    z5000.push_status_reply(epson_status_78b(1, 0, 5, 0, 0));
    z5000.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
    backend.attach(z5000);

    let ev = rx.recv().await.unwrap();
    assert!(matches!(ev, UsbHotplugEvent::Attached(s) if s.device_key == z_key));

    let mgr = make_manager(backend.clone());
    let feed_ok = mgr
        .tape_feed(&DeviceTapeFeedRequest {
            device_key: z_key.clone(),
            transport: TransportKind::Usb,
            model: "LW-Z5000".into(),
            cut: true,
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
        })
        .await;
    assert!(feed_ok.ok, "{feed_ok:?}");
    assert_eq!(backend.written_bytes(&z_key), b"\x1b{\x04+\x01,}");

    // Magnetic tape (TR=147) prohibits cut.
    backend.with_device(&z_key, |d| {
        d.push_status_reply(epson_status_78b(0, 0, 5, 147, 0));
    });
    let feed_blocked = mgr
        .tape_feed(&DeviceTapeFeedRequest {
            device_key: z_key.clone(),
            transport: TransportKind::Usb,
            model: "LW-Z5000".into(),
            cut: true,
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
        })
        .await;
    assert!(!feed_blocked.ok);
    assert_eq!(
        feed_blocked.error_code,
        Some(ErrorCode::UnsupportedOperation)
    );

    // 2. Epson persistent device settings read + write (with split CF; reply).
    let cf_hcd_1 = vec![
        0x43, 0x46, 0x3B, 0x07, 0x00, 0x3B, 0x11, 0x10, 0x3B, 0x01, 0x3B, 0xD3,
    ];
    let cr_hcd_ok = vec![
        0x43, 0x52, 0x3B, 0x08, 0x00, 0x3B, 0x11, 0x10, 0x3B, 0x00, 0x00, 0x3B, 0xD2,
    ];
    let cf_hcd_4 = vec![
        0x43, 0x46, 0x3B, 0x07, 0x00, 0x3B, 0x11, 0x10, 0x3B, 0x04, 0x3B, 0xD6,
    ];
    backend.with_device(&z_key, |d| {
        d.written_chunks.clear();
        d.push_bulk_read(cf_hcd_1[..5].to_vec());
        d.push_bulk_read(cf_hcd_1[5..].to_vec());
        d.push_bulk_read(cr_hcd_ok);
        d.push_bulk_read(cf_hcd_4);
    });
    let set_res = mgr
        .device_settings(&DeviceSettingsRequest {
            device_key: z_key.clone(),
            transport: TransportKind::Usb,
            model: "LW-Z5000".into(),
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
            op: DeviceSettingsOp::Write {
                changes: vec![SettingChange {
                    item_id: 0x1011,
                    value: 4,
                }],
            },
        })
        .await;
    assert!(set_res.ok, "{set_res:?}");
    assert_eq!(set_res.writes.len(), 1);
    assert_eq!(set_res.writes[0].previous, Some(1));
    assert_eq!(set_res.writes[0].value, 4);

    // Unknown setting item is strictly rejected before touching USB.
    let bad_set = mgr
        .device_settings(&DeviceSettingsRequest {
            device_key: z_key.clone(),
            transport: TransportKind::Usb,
            model: "LW-Z5000".into(),
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
            op: DeviceSettingsOp::Read {
                items: vec![0x9999],
            },
        })
        .await;
    assert!(!bad_set.ok);
    assert_eq!(bad_set.error_code, Some(ErrorCode::UnsupportedOperation));

    // 3. Brother Editor Lite detection + switch -> re-enumerates as Printer Class.
    let el = MockUsbDevice::brother_editor_lite("SIM-EL1");
    let el_key = el.summary.device_key.clone();
    backend.attach(el);
    let _ = rx.recv().await.unwrap();

    let el_probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: el_key.clone(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(!el_probe.ok);
    assert!(el_probe.editor_lite);
    assert_eq!(el_probe.error_code, Some(ErrorCode::EditorLiteActive));

    let sw = mgr
        .switch_editor_lite(&SwitchEditorLiteRequest {
            device_key: el_key.clone(),
            timeout_ms: Some(500),
        })
        .await;
    assert!(sw.ok, "{sw:?}");
    let new_key = sw.new_device_key.unwrap();
    assert_ne!(new_key, el_key);
    assert_eq!(
        rx.recv().await.unwrap(),
        UsbHotplugEvent::Detached { device_key: el_key }
    );
    assert!(matches!(
        rx.recv().await.unwrap(),
        UsbHotplugEvent::Attached(s) if s.device_key == new_key
    ));
}
