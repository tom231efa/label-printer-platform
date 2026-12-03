//! Mock USB session tests covering Brother QL (`ql-g`), and (via submodules) Brother TD / RJ
//! and Brother FBPL.

#[path = "usb_fbpl_tests.rs"]
mod fbpl;
#[path = "usb_ql2_tests.rs"]
mod ql2;
#[path = "usb_tdrj_tests.rs"]
mod tdrj;
#[path = "usb_vc500w_tests.rs"]
mod vc500w;

use super::*;
use crate::usb::mock::{BulkReadStep, BulkWriteRule, MockUsbBackend, MockUsbDevice};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherQlUsbPlan, ByteRange, ExpectedBrotherQlMedia, ExpectedMedia,
    IdentificationConfidence, JobPhase, RawStatusFormat, USB_CLASS_PRINTER, build_usb_device_key,
};
use sha2::{Digest, Sha256};

pub(super) fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn make_manager(backend: Arc<MockUsbBackend>) -> DeviceManager {
    DeviceManager::new(
        backend,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
}

pub(super) fn snapshot(backend: &MockUsbBackend, key: &str) -> MockUsbDevice {
    backend
        .with_device(key, |d| d.clone())
        .expect("mock device exists")
}

pub(super) fn mock_brother_usb(
    pid: u16,
    serial: &str,
    product: Option<&str>,
    mdl: Option<&str>,
) -> MockUsbDevice {
    let (device_key, _) = build_usb_device_key(VENDOR_BROTHER, pid, Some(serial), Some("1-4"));
    MockUsbDevice::new(crate::identify::UsbDeviceSummary {
        device_key,
        vid: VENDOR_BROTHER,
        pid,
        interface_class: USB_CLASS_PRINTER,
        interface_number: 0,
        serial: Some(serial.to_owned()),
        port_path: Some("1-4".into()),
        container_id: None,
        location_warning: None,
        manufacturer_string: Some("Brother".into()),
        product_string: product.map(str::to_owned),
        ieee1284_id: mdl.map(|m| format!("MFG:Brother;MDL:{m};CLS:PRINTER;")),
        hardware_id: None,
        mount_path: None,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn brother_32b_frame(
    series_code: u8,
    model_code: u8,
    country_code: u8,
    error_1: u8,
    error_2: u8,
    media_width: u8,
    media_type: u8,
    media_length: u8,
    state_type: u8,
    phase_type: u8,
    notification: u8,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = series_code;
    f[4] = model_code;
    f[5] = country_code;
    f[8] = error_1;
    f[9] = error_2;
    f[10] = media_width;
    f[11] = media_type;
    f[17] = media_length;
    f[18] = state_type;
    f[19] = phase_type;
    f[22] = notification;
    f
}

fn ql_dispatch(
    job_id: &str,
    device_key: &str,
    model: &str,
    payload: &[u8],
    pages: Vec<ByteRange>,
    expected: Option<ExpectedBrotherQlMedia>,
) -> JobDispatch {
    let total_pages = pages.len();
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        adapter: "brother_ql".into(),
        model: model.into(),
        payload_url: "https://labels.example.test/api/agent/jobs/ql/payload".into(),
        payload_ticket: "ticket-ql".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages,
        expected_media: expected.map(ExpectedMedia::BrotherQl),
        transport_plan: TransportPlan::BrotherQlUsb(BrotherQlUsbPlan {
            pages,
            chunk_size: 16,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 250,
            print_timeout_ms: 400,
        }),
    }
}

#[tokio::test]
async fn ql_identification_probe_split_dirty_bytes_and_idle_release() {
    let backend = Arc::new(MockUsbBackend::new());

    // 1. QL-810Wc alias confirms immediately via IEEE-1284 MDL.
    let ql810 = mock_brother_usb(0x209C, "QL810-1", Some("QL-810Wc"), Some("QL-810Wc"));
    backend.attach(ql810);

    // 2. QL-800 without MDL stays Candidate; probe resolves with stale + dirty + split 32B frame.
    let mut ql800 = mock_brother_usb(0x209B, "QL800-1", None, None);
    let key800 = ql800.summary.device_key.clone();
    let stale = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 29, 0x4B, 90, 0x00, 0, 0);
    let fresh = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x00, 0, 0);
    ql800.push_stale_bulk_read(stale);
    let mut noisy_part1 = vec![0xFF, 0x00, 0x80, 0x11, 0x99];
    noisy_part1.extend_from_slice(&fresh[..14]);
    ql800.push_bulk_read(noisy_part1);
    ql800.push_bulk_read(fresh[14..].to_vec());
    backend.attach(ql800);

    let mgr = make_manager(backend.clone());
    let devs = mgr.list_devices().await.unwrap();
    assert_eq!(devs.len(), 2);
    let d810 = devs.iter().find(|d| d.summary.pid == 0x209C).unwrap();
    assert_eq!(d810.adapter, "brother_ql");
    assert_eq!(d810.catalog_model.as_ref().unwrap().model, "QL-810W");
    assert_eq!(d810.confidence, IdentificationConfidence::Confirmed);

    let d800 = devs.iter().find(|d| d.summary.pid == 0x209B).unwrap();
    assert_eq!(d800.adapter, "brother_ql");
    assert_eq!(d800.confidence, IdentificationConfidence::Candidate);

    let res = mgr
        .probe(&DeviceProbeRequest {
            device_key: key800.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_ql".into()),
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(res.ok, "{res:?}");
    assert_eq!(res.status_format, Some(RawStatusFormat::Brother32b));
    assert_eq!(res.model_hint.as_deref(), Some("QL-800"));
    assert_eq!(res.series_code, Some(0x34));
    assert_eq!(res.model_code, Some(0x38));
    assert_eq!(
        res.raw_status_b64.as_deref(),
        Some(encode_b64(&fresh).as_str())
    );
    // Idle handle must be released after probe.
    assert!(!snapshot(&backend, &key800).opened);
}

#[tokio::test(start_paused = true)]
async fn ql_two_page_job_with_cooling_concurrent_probe_rejection_and_idle_release() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x209B, "QL800-2", Some("QL-800"), Some("QL-800"));
    let key = dev.summary.device_key.clone();

    let ready = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x00, 0, 0);
    let printing = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0x01, 0);
    let cool_start = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x05, 0, 0x03);
    let cool_end = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x05, 0, 0x04);
    let done = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x01, 0, 0);
    let waiting = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0, 0);

    // Pre-check reply.
    dev.push_bulk_read(ready.clone());
    // Page 1: delayed Printing -> CoolingStarted -> CoolingFinished -> Completed -> Waiting.
    dev.bulk_reads.push_back(BulkReadStep::Bytes {
        data: printing.clone(),
        delay: Duration::from_millis(45),
    });
    dev.push_bulk_read(cool_start);
    dev.push_bulk_read(cool_end);
    dev.push_bulk_read(done.clone());
    dev.push_bulk_read(waiting.clone());
    // Page 2: coalesced 3-frame burst in one Bulk-IN read.
    let mut burst = printing;
    burst.extend_from_slice(&done);
    burst.extend_from_slice(&waiting);
    dev.push_bulk_read(burst);
    // Follow-up probe after job finishes.
    dev.push_bulk_read(ready);
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let payload = b"QL_PAGE_1_BYTES_0123456789QL_PAGE_2_BYTES_0123456789".to_vec();
    let dispatch = ql_dispatch(
        "job-ql-1",
        &key,
        "QL-800",
        &payload,
        vec![
            ByteRange { offset: 0, len: 26 },
            ByteRange {
                offset: 26,
                len: 26,
            },
        ],
        // Normalized 0x0A continuous matches device's 0x4A continuous.
        Some(ExpectedBrotherQlMedia {
            series_code: 0x34,
            model_code: 0x38,
            media_type: 0x0A,
            media_width_code: 62,
            media_length_code: 0,
            require_two_color_detected: false,
        }),
    );

    let (tx, mut rx) = mpsc::unbounded_channel();
    let mgr_probe = mgr.clone();
    let key_probe = key.clone();
    let probe_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        mgr_probe
            .probe(&DeviceProbeRequest {
                device_key: key_probe,
                transport: TransportKind::Usb,
                adapter: Some("brother_ql".into()),
                model: None,
                timeout_ms: Some(250),
                no_connect: false,
            })
            .await
    });

    let res = mgr.execute_job(&dispatch, &payload, Some(tx)).await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 2);
    assert_eq!(res.transmitted_pages, Some(2));
    assert_eq!(res.final_raw_status_b64, Some(encode_b64(&waiting)));

    // Concurrent probe during active print must be rejected immediately.
    let probe_during = probe_task.await.unwrap();
    assert!(!probe_during.ok);
    assert_eq!(probe_during.error_code, Some(ErrorCode::DeviceBusyPrinting));

    let mut phases = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        phases.push(ev.phase);
    }
    assert!(phases.contains(&JobPhase::PreCheckPassed));
    assert!(phases.contains(&JobPhase::WritingStarted));
    assert!(phases.contains(&JobPhase::WaitingHardware));
    assert_eq!(
        phases
            .iter()
            .filter(|&&p| p == JobPhase::PageConfirmed)
            .count(),
        2
    );

    // Exactly one `ESC i S` was written before printing (never during printing).
    let snap = snapshot(&backend, &key);
    assert!(!snap.opened);
    let esc_i_s_count = snap
        .written_chunks
        .iter()
        .filter(|c| c.as_slice() == [0x1B, 0x69, 0x53])
        .count();
    assert_eq!(esc_i_s_count, 1);

    // Replay of already-started job is blocked by WriteJournal.
    let replay = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(replay.outcome, JobOutcome::PreStartFailed);
    assert_eq!(replay.error_code, Some(ErrorCode::InvalidRequest));

    // Idle handle was released so a follow-up probe succeeds cleanly.
    let after = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_ql".into()),
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(after.ok, "{after:?}");
    assert!(!snapshot(&backend, &key).opened);
}

#[tokio::test]
async fn ql_pre_start_failures_and_mid_print_interrupt_error_and_media_change() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x209B, "QL800-3", Some("QL-800"), Some("QL-800"));
    let key = dev.summary.device_key.clone();

    let die_cut_29x90 = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 29, 0x4B, 90, 0x00, 0, 0);
    let busy_in_use = brother_32b_frame(0x34, 0x38, 0x30, 0x10, 0, 62, 0x4A, 0, 0x00, 0, 0);
    let ready_62 = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x00, 0, 0);
    let printing = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0x01, 0);
    let done = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x01, 0, 0);
    let waiting = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0, 0);
    let mid_cover_open = brother_32b_frame(0x34, 0x38, 0x30, 0, 0x10, 62, 0x4A, 0, 0x02, 0, 0);

    // 1. Pre-start media mismatch (expected 62mm continuous, loaded 29x90 die-cut).
    dev.push_bulk_read(die_cut_29x90);
    // 2. Pre-start busy (Printer in use bit in error_1).
    dev.push_bulk_read(busy_in_use);
    // 3. Mid-print error on page 2 (page 1 completes, page 2 fails with cover open).
    dev.push_bulk_read(ready_62.clone());
    dev.push_bulk_read(printing.clone());
    dev.push_bulk_read(done.clone());
    dev.push_bulk_read(waiting.clone());
    dev.push_bulk_read(mid_cover_open);
    // 4. Mid-print write detach on page 2.
    dev.push_bulk_read(ready_62);
    dev.push_bulk_read(printing);
    dev.push_bulk_read(done);
    dev.push_bulk_read(waiting);
    // Write rules:
    // Job 1 (pre-start fail): ESC i S (1 write)
    // Job 2 (pre-start busy): ESC i S (1 write)
    // Job 3 (mid-print cover open): ESC i S + page1 + page2 (3 writes)
    // Job 4 (write detach on page 2): ESC i S + page1 + detach on page2
    for _ in 0..7 {
        dev.bulk_writes.push_back(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        });
    }
    dev.bulk_writes.push_back(BulkWriteRule::Detached);
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let payload = b"QL_PAGE_A_012345QL_PAGE_B_012345".to_vec();
    let pages = vec![
        ByteRange { offset: 0, len: 16 },
        ByteRange {
            offset: 16,
            len: 16,
        },
    ];
    let exp = ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x38,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color_detected: false,
    };

    let r1 = mgr
        .execute_job(
            &ql_dispatch(
                "job-ql-m1",
                &key,
                "QL-800",
                &payload,
                pages.clone(),
                Some(exp.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r1.outcome, JobOutcome::PreStartFailed);
    assert!(!r1.busy);
    assert_eq!(r1.error_code, Some(ErrorCode::MediaChanged));
    assert!(!mgr.journal().has_started("job-ql-m1"));

    let r2 = mgr
        .execute_job(
            &ql_dispatch(
                "job-ql-m2",
                &key,
                "QL-800",
                &payload,
                pages.clone(),
                Some(exp.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r2.outcome, JobOutcome::PreStartFailed);
    assert!(r2.busy);
    assert_eq!(r2.error_code, Some(ErrorCode::DeviceBusyExternal));
    assert!(!mgr.journal().has_started("job-ql-m2"));

    let r3 = mgr
        .execute_job(
            &ql_dispatch(
                "job-ql-m3",
                &key,
                "QL-800",
                &payload,
                pages.clone(),
                Some(exp.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r3.outcome, JobOutcome::Uncertain);
    assert_eq!(r3.confirmed_pages, 1);
    assert_eq!(r3.transmitted_pages, Some(2));
    assert_eq!(r3.error_code, Some(ErrorCode::DeviceErrorState));

    let r4 = mgr
        .execute_job(
            &ql_dispatch(
                "job-ql-m4",
                &key,
                "QL-800",
                &payload,
                pages.clone(),
                Some(exp.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r4.outcome, JobOutcome::Uncertain);
    assert_eq!(r4.confirmed_pages, 1);
    assert_eq!(r4.transmitted_pages, Some(2));
    assert_eq!(r4.error_code, Some(ErrorCode::DeviceDetached));
    assert!(!snapshot(&backend, &key).opened);

    // 5. Mid-print media depleted on page 1 completion frame (`media_type == 0x00`) -> Uncertain with confirmed=0.
    let empty_waiting = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 0, 0x00, 0, 0x06, 0, 0);
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.bulk_writes.clear();
        d.push_bulk_read(brother_32b_frame(
            0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x00, 0, 0,
        ));
        d.push_bulk_read(brother_32b_frame(
            0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0x01, 0,
        ));
        d.push_bulk_read(brother_32b_frame(
            0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x01, 0, 0,
        ));
        d.push_bulk_read(empty_waiting);
    });
    let r5 = mgr
        .execute_job(
            &ql_dispatch("job-ql-m5", &key, "QL-800", &payload, pages, Some(exp)),
            &payload,
            None,
        )
        .await;
    assert_eq!(r5.outcome, JobOutcome::Uncertain);
    assert_eq!(r5.confirmed_pages, 0);
    assert_eq!(r5.transmitted_pages, Some(1));
    assert_eq!(r5.error_code, Some(ErrorCode::DeviceErrorState));
    assert!(!snapshot(&backend, &key).opened);
}

#[tokio::test]
async fn ql_two_color_pre_start_check_and_print_completion() {
    let backend = Arc::new(MockUsbBackend::new());
    let dev = mock_brother_usb(0x209B, "QL800-BI", Some("QL-800"), Some("QL-800"));
    let key = dev.summary.device_key.clone();
    backend.attach(dev);
    let mgr = make_manager(backend.clone());

    let mut ready_mono = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x00, 0, 0);
    ready_mono[25] = 0x00;
    let mut ready_bicolor = ready_mono.clone();
    ready_bicolor[25] = 0x80;
    let mut printing_bicolor =
        brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0x01, 0);
    printing_bicolor[25] = 0x80;
    let mut done_bicolor = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x01, 0, 0);
    done_bicolor[25] = 0x80;
    let mut waiting_bicolor = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0, 0);
    waiting_bicolor[25] = 0x80;

    // Sample two-color payload containing `ESC i K 01` and paired `w 01` / `w 02` commands.
    let payload = vec![
        0x1B, 0x40, 0x1B, 0x69, 0x21, 0x00, 0x1B, 0x69, 0x4B, 0x09, 0x77, 0x01, 0x02, 0xFF, 0x00,
        0x77, 0x02, 0x02, 0x00, 0xFF, 0x1A,
    ];
    let pages = vec![ByteRange {
        offset: 0,
        len: payload.len(),
    }];

    // 1. Hardware-detected two-color job swapped to byte-25-clear roll -> PreStartFailed (0 print bytes).
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ready_mono.clone());
    });
    let exp_hw = ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x38,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color_detected: true,
    };
    let rejected = mgr
        .execute_job(
            &ql_dispatch(
                "job-ql-bi-reject",
                &key,
                "QL-800",
                &payload,
                pages.clone(),
                Some(exp_hw.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(rejected.outcome, JobOutcome::PreStartFailed);
    assert!(!rejected.busy);
    assert_eq!(rejected.error_code, Some(ErrorCode::MediaChanged));
    assert_eq!(rejected.message.as_deref(), Some("未装黑红卷"));
    assert_eq!(
        snapshot(&backend, &key).written_chunks,
        vec![vec![0x1B, 0x69, 0x53]]
    );
    assert!(!mgr.journal().has_started("job-ql-bi-reject"));

    // 2. Manual operator confirmation (`require_two_color_detected = false`) proceeds when byte 25 = 0x00.
    let printing_mono = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0x01, 0);
    let done_mono = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x01, 0, 0);
    let waiting_mono = brother_32b_frame(0x34, 0x38, 0x30, 0, 0, 62, 0x4A, 0, 0x06, 0, 0);
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ready_mono);
        d.push_bulk_read(printing_mono);
        d.push_bulk_read(done_mono);
        d.push_bulk_read(waiting_mono);
    });
    let exp_manual = ExpectedBrotherQlMedia {
        require_two_color_detected: false,
        ..exp_hw.clone()
    };
    let manual_ok = mgr
        .execute_job(
            &ql_dispatch(
                "job-ql-bi-manual",
                &key,
                "QL-800",
                &payload,
                pages.clone(),
                Some(exp_manual),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(manual_ok.outcome, JobOutcome::Completed, "{manual_ok:?}");
    assert_eq!(manual_ok.confirmed_pages, 1);
    assert_eq!(
        snapshot(&backend, &key).written_chunks,
        vec![vec![0x1B, 0x69, 0x53], payload.clone()]
    );

    // 3. Hardware-detected two-color roll (`byte 25 = 0x80`) completes and preserves final status frame.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ready_bicolor);
        d.push_bulk_read(printing_bicolor);
        d.push_bulk_read(done_bicolor);
        d.push_bulk_read(waiting_bicolor.clone());
    });
    let hw_ok = mgr
        .execute_job(
            &ql_dispatch(
                "job-ql-bi-hw",
                &key,
                "QL-800",
                &payload,
                pages,
                Some(exp_hw),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(hw_ok.outcome, JobOutcome::Completed, "{hw_ok:?}");
    assert_eq!(hw_ok.confirmed_pages, 1);
    assert_eq!(
        hw_ok.final_raw_status_b64,
        Some(encode_b64(&waiting_bicolor))
    );
    assert_eq!(
        snapshot(&backend, &key).written_chunks,
        vec![vec![0x1B, 0x69, 0x53], payload]
    );
    assert!(!snapshot(&backend, &key).opened);
}
