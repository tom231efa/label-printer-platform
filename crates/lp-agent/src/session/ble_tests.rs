//! Unit & integration tests for BLE GATT discovery, bounded scan cadence, Brother & Epson
//! probing/printing, disconnect uncertainty handling, and no-soft-reset guarantees.

use super::*;
use crate::{
    ble::{
        BleError,
        mock::{MockBleBackend, MockBleDevice, epson_ble_bdc_st2_36b},
    },
    usb::mock::{MockUsbBackend, brother_status_frame},
};
use lp_agent_proto::{
    BrotherBlePlan, BrotherNotifyMode, ByteRange, EpsonBlePlan, EpsonCompletionMode,
    EpsonGroupPlan, ExpectedBrotherMedia, ExpectedEpsonMedia, ExpectedMedia,
    IdentificationConfidence, JobPhase, RawStatusFormat,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::atomic::Ordering};

const EPSON_SOFT_RESET_CMD: [u8; 6] = [0x1B, 0x7B, 0x03, 0x21, 0x21, 0x7D];
const EPSON_I_STREAM_ON: [u8; 8] = [0x1B, 0x7B, 0x05, 0x49, 0x05, 0x00, 0x4E, 0x7D];
const EPSON_I_SINGLE: [u8; 8] = [0x1B, 0x7B, 0x05, 0x49, 0x00, 0x00, 0x49, 0x7D];

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn brother_status_with_series(
    series_code: u8,
    model_code: u8,
    width_mm: u8,
    media_type: u8,
    state_type: u8,
    phase_type: u8,
) -> Vec<u8> {
    let mut f = brother_status_frame(
        model_code, width_mm, media_type, state_type, phase_type, 0, 0,
    );
    f[3] = series_code;
    f
}

fn make_ble_manager(ble: Arc<MockBleBackend>) -> DeviceManager {
    DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_ble(ble)
}

#[tokio::test(start_paused = true)]
async fn ble_discovery_filters_whitelist_enforces_scan_cooldown_and_skips_scan_while_printing() {
    let ble = Arc::new(MockBleBackend::new());

    // Non-printer peripheral must never be opened or reported.
    let beacon_key = ble.attach(MockBleDevice::non_printer(1, "SmartTag", true));

    // Paired Brother PT-P320BT (0x30/0x83) and PT-N25BT (0x41/0x30).
    let mut p320 = MockBleDevice::brother_pt_p320bt(2);
    p320.push_reply(brother_status_with_series(0x30, 0x83, 12, 0x01, 0x00, 0x00));
    let p320_key = ble.attach(p320);

    let mut n25 = MockBleDevice::brother_pt_n25bt(3);
    n25.push_reply(brother_status_with_series(0x41, 0x30, 12, 0x01, 0x00, 0x00));
    let n25_key = ble.attach(n25);

    // Paired Epson LW-C630 and LW-C650.
    let mut c630 = MockBleDevice::epson_lw_c630(4);
    c630.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0));
    let c630_key = ble.attach(c630);

    // Unpaired advertising Brother BLE printer: discovered via bounded scan, never auto-connected.
    let unpaired = MockBleDevice::brother_ble(5, "PT-P320BT9999", false);
    let unpaired_key = ble.attach(unpaired);

    // Paired Brother BLE returning a non-BLE model code (PT-P710BT 0x30/0x76) is rejected.
    let mut dual_bt = MockBleDevice::brother_ble(6, "PT-P710BT4321", true);
    dual_bt.push_reply(brother_status_with_series(0x30, 0x76, 12, 0x01, 0x00, 0x00));
    let dual_bt_key = ble.attach(dual_bt);

    let mgr = make_ble_manager(ble.clone());
    assert!(mgr.has_ble());
    assert_eq!(mgr.ble_max_concurrent_connections(), 3);
    assert!(mgr.supported_transports().contains(&TransportKind::Ble));

    let first = mgr.list_ble_devices().await;
    assert_eq!(ble.scan_count(), 1);
    let keys: Vec<&str> = first
        .iter()
        .map(|d| d.summary.device_key.as_str())
        .collect();
    assert!(!keys.contains(&beacon_key.as_str()));
    assert!(!keys.contains(&dual_bt_key.as_str()));
    assert!(keys.contains(&p320_key.as_str()));
    assert!(keys.contains(&n25_key.as_str()));
    assert!(keys.contains(&c630_key.as_str()));
    assert!(keys.contains(&unpaired_key.as_str()));

    assert!(ble.events(&beacon_key).is_empty());
    assert!(ble.events(&unpaired_key).is_empty());

    let p320_dev = first
        .iter()
        .find(|d| d.summary.device_key == p320_key)
        .unwrap();
    assert_eq!(p320_dev.catalog_model.as_ref().unwrap().model, "PT-P320BT");
    assert_eq!(p320_dev.confidence, IdentificationConfidence::Confirmed);
    assert!(p320_dev.online);

    let n25_dev = first
        .iter()
        .find(|d| d.summary.device_key == n25_key)
        .unwrap();
    assert_eq!(n25_dev.catalog_model.as_ref().unwrap().model, "PT-N25BT");
    assert_eq!(n25_dev.confidence, IdentificationConfidence::Confirmed);
    assert!(n25_dev.online);

    let c630_dev = first
        .iter()
        .find(|d| d.summary.device_key == c630_key)
        .unwrap();
    assert_eq!(c630_dev.catalog_model.as_ref().unwrap().model, "LW-C630");
    assert!(c630_dev.online);

    let unpaired_dev = first
        .iter()
        .find(|d| d.summary.device_key == unpaired_key)
        .unwrap();
    assert!(!unpaired_dev.online);
    assert_eq!(unpaired_dev.confidence, IdentificationConfidence::Candidate);

    // Immediate second call respects scan cooldown (no second scan).
    let _ = mgr.list_ble_devices().await;
    assert_eq!(ble.scan_count(), 1);

    // Advance virtual clock past scan cooldown, mark one BLE slot busy printing -> scan MUST be skipped.
    tokio::time::advance(mgr.config().ble_scan_interval + Duration::from_millis(20)).await;
    let slot = mgr.slot_for(TransportKind::Ble, &p320_key);
    slot.busy_printing.store(true, Ordering::Release);
    let _ = mgr.list_ble_devices().await;
    assert_eq!(ble.scan_count(), 1);
    slot.busy_printing.store(false, Ordering::Release);

    // Once printing ends and cooldown elapsed, next poll runs a fresh bounded scan.
    let _ = mgr.list_ble_devices().await;
    assert_eq!(ble.scan_count(), 2);
    assert_eq!(ble.active_connections(), 0);
}

#[tokio::test]
async fn brother_ble_probe_print_job_and_mid_job_disconnect_behave_like_official_transport() {
    let ble = Arc::new(MockBleBackend::new());
    let mut p320 = MockBleDevice::brother_pt_p320bt(10);
    let ready = brother_status_with_series(0x30, 0x83, 12, 0x01, 0x00, 0x00);
    let printing = brother_status_with_series(0x30, 0x83, 12, 0x01, 0x06, 0x01);
    let done = brother_status_with_series(0x30, 0x83, 12, 0x01, 0x01, 0x00);
    let waiting = brother_status_with_series(0x30, 0x83, 12, 0x01, 0x06, 0x00);
    p320.push_reply(ready.clone()); // probe
    p320.push_reply(ready.clone()); // pre-check
    p320.push_reply(printing);
    p320.push_reply(done);
    p320.push_reply(waiting);
    let key = ble.attach(p320);

    let mgr = make_ble_manager(ble.clone());
    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::Ble,
            adapter: Some("brother_raster".into()),
            model: Some("PT-P320BT".into()),
            timeout_ms: Some(500),
            no_connect: false,
        })
        .await;
    assert!(probe.ok, "{probe:?}");
    assert_eq!(probe.model_hint.as_deref(), Some("PT-P320BT"));
    assert_eq!(probe.status_format, Some(RawStatusFormat::Brother32b));
    assert_eq!(ble.active_connections(), 0);

    let mut page = vec![0x00; 100];
    page.extend_from_slice(
        b"\x1b@\x1biR\x01\x1biz\x86\x01\x0c\x00\x05\x00\x00\x00\x00\x00G\x02\x00\xff\xff\x1a",
    );
    let dispatch = JobDispatch {
        job_id: "ble-job-br-1".into(),
        device_key: key.clone(),
        transport: TransportKind::Ble,
        adapter: "brother_raster".into(),
        model: "PT-P320BT".into(),
        payload_url: "/api/agent/jobs/ble-job-br-1/payload".into(),
        payload_ticket: "t1".into(),
        payload_sha256: sha256_hex(&page),
        payload_bytes: page.len(),
        total_pages: 1,
        expected_media: Some(ExpectedMedia::Brother(ExpectedBrotherMedia {
            model_code: 0x83,
            media_type: 0x01,
            media_width_code: 12,
            media_length_mm: 0,
            tape_color: 0x01,
            text_color: 0x08,
        })),
        transport_plan: TransportPlan::BrotherBle(BrotherBlePlan {
            pages: vec![ByteRange {
                offset: 0,
                len: page.len(),
            }],
            chunk_size: 1_024,
            invalidate_bytes: 100,
            mtu_request: 512,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 500,
            print_timeout_ms: 2_000,
        }),
    };

    let (ptx, mut prx) = mpsc::unbounded_channel();
    let res = mgr.execute_job(&dispatch, &page, Some(ptx)).await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 1);
    assert_eq!(ble.active_connections(), 0);

    // Exact logical bytes written after pre-check `ESC i S` must match `page` verbatim.
    let written = ble.logical_written(&key);
    assert!(contains_subslice(&written, &page));

    let mut phases = Vec::new();
    while let Ok(p) = prx.try_recv() {
        phases.push(p.phase);
    }
    assert!(phases.contains(&JobPhase::PreCheckPassed));
    assert!(phases.contains(&JobPhase::WritingStarted));
    assert!(phases.contains(&JobPhase::PageConfirmed));

    // Mid-job disconnect after WritingStarted MUST return Uncertain (never retry).
    // Pre-check `ESC i S` adds 3 bytes to `logical_written`, so triggering at `+ 3` fails page 1 write.
    ble.with_device(&key, |d| {
        d.push_reply(ready.clone());
        d.write_fail_after_bytes = Some(d.logical_written.len() + 3);
        d.write_fail_error = Some(BleError::Detached);
    });
    let mut dispatch2 = dispatch.clone();
    dispatch2.job_id = "ble-job-br-2".into();
    let res2 = mgr.execute_job(&dispatch2, &page, None).await;
    assert_eq!(res2.outcome, JobOutcome::Uncertain, "{res2:?}");
    assert_eq!(res2.error_code, Some(ErrorCode::DeviceDetached));
    assert_eq!(ble.active_connections(), 0);
}

#[tokio::test]
async fn epson_ble_dsps_probe_and_print_job_never_send_soft_reset_and_complete_by_pp() {
    let ble = Arc::new(MockBleBackend::new());
    let mut c650 = MockBleDevice::epson_lw_c650(12);
    // 1: probe, 2: pre-check, 3: moving pp=0, 4: idle pp=1
    c650.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0));
    c650.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0));
    c650.push_reply(epson_ble_bdc_st2_36b(0x01, 0x00, 0x00, 0x05, 0x00, 0));
    c650.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 1));
    let key = ble.attach(c650);

    let mgr = make_ble_manager(ble.clone());
    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::Ble,
            adapter: Some("epson_labelworks".into()),
            model: Some("LW-C650".into()),
            timeout_ms: Some(500),
            no_connect: false,
        })
        .await;
    assert!(probe.ok, "{probe:?}");
    assert_eq!(probe.model_hint.as_deref(), Some("LW-C650"));
    assert_eq!(probe.status_format, Some(RawStatusFormat::EpsonBdcSt2));

    let mut group_bytes = b"\x1b{\x04G\x00\x47}".to_vec();
    group_bytes.extend_from_slice(b"\x1b{\x03@\x40}");
    let dispatch = JobDispatch {
        job_id: "ble-job-ep-1".into(),
        device_key: key.clone(),
        transport: TransportKind::Ble,
        adapter: "epson_labelworks".into(),
        model: "LW-C650".into(),
        payload_url: "/api/agent/jobs/ble-job-ep-1/payload".into(),
        payload_ticket: "t2".into(),
        payload_sha256: sha256_hex(&group_bytes),
        payload_bytes: group_bytes.len(),
        total_pages: 1,
        expected_media: Some(ExpectedMedia::Epson(ExpectedEpsonMedia {
            media_width_code: 0x05,
            media_type: 0x00,
            raw_fields: BTreeMap::new(),
        })),
        transport_plan: TransportPlan::EpsonBle(EpsonBlePlan {
            groups: vec![EpsonGroupPlan {
                offset: 0,
                len: group_bytes.len(),
                expected_pages: 1,
            }],
            chunk_size: 1_024,
            mtu_request: 247,
            speed_type: 1,
            completion_mode: EpsonCompletionMode::PageCounter,
            status_timeout_ms: 500,
            completion_timeout_ms: 2_000,
        }),
    };

    let res = mgr.execute_job(&dispatch, &group_bytes, None).await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 1);
    assert_eq!(ble.active_connections(), 0);

    let written = ble.logical_written(&key);
    assert!(contains_subslice(&written, &EPSON_I_STREAM_ON));
    assert!(contains_subslice(&written, &group_bytes));
    assert!(contains_subslice(&written, &EPSON_I_SINGLE));
    assert!(!contains_subslice(&written, &EPSON_SOFT_RESET_CMD));

    // Pre-start error state (error != 0) MUST return PreStartFailed with 0 job bytes written.
    let before_len = written.len();
    ble.with_device(&key, |d| {
        d.push_reply(epson_ble_bdc_st2_36b(0x00, 0x02, 0x00, 0x05, 0x00, 1));
    });
    let mut dispatch2 = dispatch.clone();
    dispatch2.job_id = "ble-job-ep-2".into();
    let res2 = mgr.execute_job(&dispatch2, &group_bytes, None).await;
    assert_eq!(res2.outcome, JobOutcome::PreStartFailed, "{res2:?}");
    assert_eq!(res2.error_code, Some(ErrorCode::DeviceErrorState));
    assert!(!contains_subslice(
        &ble.logical_written(&key)[before_len..],
        &group_bytes
    ));
}
