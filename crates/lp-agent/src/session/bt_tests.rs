//! Comprehensive unit & integration tests for Bluetooth Classic (SPP / RFCOMM) discovery,
//! Brother & Epson status/print sessions, error mapping, idle release, and USB+BT coexistence.

#[path = "bt_families_tests.rs"]
mod families;

use super::*;
use crate::{
    bt::mock::{
        BtReadStep, BtWriteRule, MockBtClassicBackend, MockBtDevice, epson_ascii_bdc_st_frame,
        epson_bdc_st2_78b_frame,
    },
    channel::ChannelError,
    usb::mock::{MockUsbBackend, MockUsbDevice, brother_status_frame},
};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::{
    AgentEndpoint, BrotherBtClassicPlan, BrotherNotifyMode, ByteRange, DeviceSettingsOp,
    EpsonBtClassicPlan, EpsonBtStatusProtocol, EpsonCompletionMode, EpsonGroupPlan,
    ExpectedBrotherMedia, ExpectedEpsonMedia, ExpectedMedia, IdentificationConfidence, JobPhase,
    RawStatusFormat, SettingChange,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const EPSON_Q_SINGLE: [u8; 8] = [0x1B, 0x7B, 0x05, 0x51, 0x00, 0x00, 0x51, 0x7D];
const EPSON_Q_STREAM_ON: [u8; 8] = [0x1B, 0x7B, 0x05, 0x51, 0x05, 0x00, 0x56, 0x7D];
const EPSON_I_SINGLE: [u8; 8] = [0x1B, 0x7B, 0x05, 0x49, 0x00, 0x00, 0x49, 0x7D];
const EPSON_I_STREAM_ON: [u8; 8] = [0x1B, 0x7B, 0x05, 0x49, 0x05, 0x00, 0x4E, 0x7D];
const EPSON_SOFT_RESET_CMD: [u8; 6] = [0x1B, 0x7B, 0x03, 0x21, 0x21, 0x7D];

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn make_bt_manager(usb: Arc<MockUsbBackend>, bt: Arc<MockBtClassicBackend>) -> DeviceManager {
    DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_bluetooth(bt)
}

#[tokio::test]
async fn bt_discovery_prefilter_brother_authoritative_refinement_and_unpair() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());

    // Non-printer headset (no SPP) & non-whitelisted SPP peripheral must never be opened or reported.
    let headset_key = bt.attach(MockBtDevice::non_printer_headset(1));
    let unknown_spp =
        MockBtDevice::new([0x02, 0, 0, 0xBB, 0, 2], Some("BarcodeScanner"), true, true);
    let unknown_key = bt.attach(unknown_spp);

    // Epson paired printers confirm model via SPP + name_filters and verify reachability once via Q/I.
    let mut c410 = MockBtDevice::epson_lw_c410(1);
    c410.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let c410_key = bt.attach(c410);
    let mut c610 = MockBtDevice::epson_lw_c610(2);
    c610.push_read(epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 0, true));
    let c610_key = bt.attach(c610);

    // Brother PT-P710BT (0x30/0x76, insecure_rfcomm = true) confirms via ESC i S.
    let mut p710 = MockBtDevice::brother_pt_p710bt(1);
    p710.push_read(brother_status_frame(0x76, 24, 0x01, 0x00, 0x00, 0, 0));
    let p710_key = bt.attach(p710);

    // Brother PT-P300BT (BT-only, 0x30/0x72, insecure_rfcomm = true) confirms via ESC i S.
    let mut p300 = MockBtDevice::brother_pt_p300bt(1);
    p300.push_read(brother_status_frame(0x72, 12, 0x01, 0x00, 0x00, 0, 0));
    let p300_key = bt.attach(p300);

    // Unlisted Brother QL model (passes prefix pre-filter, returns non-whitelisted model_code 0x41).
    let mut ql = MockBtDevice::new(
        [0x02, 0, 0, 0x82, 0x0B, 3],
        Some("QL-820NWB_0001"),
        true,
        true,
    );
    ql.push_read(brother_status_frame(0x41, 62, 0x0A, 0x00, 0x00, 0, 0));
    let ql_key = bt.attach(ql);

    // Powered-off Brother PT-P910BT: fails connect with Detached -> Candidate, online=false.
    let mut p910 = MockBtDevice::brother_pt_p910bt(1);
    p910.connect_error = Some(ChannelError::Detached);
    let p910_key = bt.attach(p910);

    let mgr = make_bt_manager(usb, bt.clone());
    let first = mgr.list_bt_devices().await;
    let keys: Vec<&str> = first
        .iter()
        .map(|d| d.summary.device_key.as_str())
        .collect();
    assert!(!keys.contains(&headset_key.as_str()));
    assert!(!keys.contains(&unknown_key.as_str()));
    assert!(!keys.contains(&ql_key.as_str()));
    assert!(keys.contains(&c410_key.as_str()));
    assert!(keys.contains(&c610_key.as_str()));
    assert!(keys.contains(&p710_key.as_str()));
    assert!(keys.contains(&p300_key.as_str()));
    assert!(keys.contains(&p910_key.as_str()));

    // Non-whitelisted devices were never connected; Epson printers each ran 1 read-only Q/I reachability check.
    assert_eq!(bt.total_connects(&headset_key), 0);
    assert_eq!(bt.total_connects(&unknown_key), 0);
    assert_eq!(bt.total_connects(&c410_key), 1);
    assert_eq!(bt.total_connects(&c610_key), 1);

    // Brother PT-P710BT & PT-P300BT used insecure RFCOMM; PT-P910BT used standard RFCOMM.
    assert!(bt.last_connect_opts(&p710_key).unwrap().insecure_rfcomm);
    assert!(bt.last_connect_opts(&p300_key).unwrap().insecure_rfcomm);
    assert!(!bt.last_connect_opts(&p910_key).unwrap().insecure_rfcomm);

    // Verify authoritative models and online/confidence states.
    let find = |k: &str| first.iter().find(|d| d.summary.device_key == k).unwrap();
    assert!(find(&c410_key).online);
    assert!(find(&c610_key).online);
    assert_eq!(
        find(&p710_key).catalog_model.as_ref().unwrap().model,
        "PT-P710BT"
    );
    assert_eq!(
        find(&p710_key).confidence,
        IdentificationConfidence::Confirmed
    );
    assert_eq!(
        find(&p300_key).catalog_model.as_ref().unwrap().model,
        "PT-P300BT"
    );
    assert_eq!(
        find(&p300_key).confidence,
        IdentificationConfidence::Confirmed
    );
    assert!(find(&p910_key).catalog_model.is_none());
    assert_eq!(
        find(&p910_key).confidence,
        IdentificationConfidence::Candidate
    );
    assert!(!find(&p910_key).online);

    // Cooldown prevents spamming connect on powered-off PT-P910BT, and cached Brother/Epson devices need no re-probe.
    let p710_connects = bt.total_connects(&p710_key);
    let p910_connects = bt.total_connects(&p910_key);
    let _second = mgr.list_bt_devices().await;
    assert_eq!(bt.total_connects(&p710_key), p710_connects);
    assert_eq!(bt.total_connects(&p910_key), p910_connects);
    assert_eq!(bt.total_connects(&c410_key), 1);
    assert_eq!(bt.total_connects(&c610_key), 1);

    // When PT-P910BT powers on and is explicitly probed, cache upgrades it to Confirmed.
    bt.set_connect_error(&p910_key, None);
    bt.push_read(
        &p910_key,
        brother_status_frame(0x78, 36, 0x01, 0x00, 0x00, 0, 0),
    );
    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: p910_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe.ok);
    assert_eq!(probe.model_hint.as_deref(), Some("PT-P910BT"));
    assert_eq!(probe.status_format, Some(RawStatusFormat::Brother32b));

    let third = mgr.list_bt_devices().await;
    let upgraded = third
        .iter()
        .find(|d| d.summary.device_key == p910_key)
        .unwrap();
    assert_eq!(upgraded.catalog_model.as_ref().unwrap().model, "PT-P910BT");
    assert_eq!(upgraded.confidence, IdentificationConfidence::Confirmed);
    assert!(upgraded.online);

    // All handles are closed immediately when idle.
    for k in [
        &p710_key, &p300_key, &ql_key, &p910_key, &c410_key, &c610_key,
    ] {
        assert_eq!(bt.open_count(k), 0, "handle leaked on {k}");
    }

    // Unpairing removes device from subsequent listing.
    bt.detach(&p710_key);
    let after_unpair = mgr.list_bt_devices().await;
    assert!(
        !after_unpair
            .iter()
            .any(|d| d.summary.device_key == p710_key)
    );
}

#[tokio::test(start_paused = true)]
async fn bt_brother_two_page_job_concurrent_probe_rejection_and_disconnect() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());
    let mut dev = MockBtDevice::brother_pt_p710bt(9);
    // Split pre-check status across 2 chunks, then 2 pages of 3-frame notifications (including sticky frame).
    let pre = brother_status_frame(0x76, 24, 0x01, 0x00, 0x00, 0, 0);
    dev.push_read(pre[..11].to_vec());
    dev.push_read(pre[11..].to_vec());

    // Page 1: delayed printing frame (lets concurrent probe run while printing), then sticky completed+waiting.
    dev.push_read_step(BtReadStep::DelayData(
        Duration::from_millis(40),
        brother_status_frame(0x76, 24, 0x01, 0x06, 0x01, 0, 0),
    ));
    let mut p1_sticky = brother_status_frame(0x76, 24, 0x01, 0x01, 0x00, 0, 0);
    p1_sticky.extend_from_slice(&brother_status_frame(0x76, 24, 0x01, 0x06, 0x00, 0, 0));
    dev.push_read(p1_sticky);

    // Page 2: 3 frames.
    dev.push_read(brother_status_frame(0x76, 24, 0x01, 0x06, 0x01, 0, 0));
    dev.push_read(brother_status_frame(0x76, 24, 0x01, 0x01, 0x00, 0, 0));
    dev.push_read(brother_status_frame(0x76, 24, 0x01, 0x06, 0x00, 0, 0));
    let key = bt.attach(dev);

    let mgr = make_bt_manager(usb, bt.clone());
    let payload = [vec![0xAA; 1_200], vec![0xBB; 800]].concat();
    let dispatch = JobDispatch {
        job_id: "job-bt-brother-1".into(),
        device_key: key.clone(),
        transport: TransportKind::BtClassic,
        adapter: "brother_raster".into(),
        model: "PT-P710BT".into(),
        payload_url: "/api/agent/jobs/job-bt-brother-1/payload".into(),
        payload_ticket: "t-1".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 2,
        expected_media: Some(ExpectedMedia::Brother(ExpectedBrotherMedia {
            model_code: 0x76,
            media_type: 0x01,
            media_width_code: 24,
            media_length_mm: 0,
            tape_color: 0x01,
            text_color: 0x08,
        })),
        transport_plan: TransportPlan::BrotherBtClassic(BrotherBtClassicPlan {
            pages: vec![
                ByteRange {
                    offset: 0,
                    len: 1_200,
                },
                ByteRange {
                    offset: 1_200,
                    len: 800,
                },
            ],
            chunk_size: 1_000,
            invalidate_bytes: 100,
            insecure_rfcomm: true,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            post_connect_delay_ms: 0,
            pre_close_delay_ms: 0,
            status_timeout_ms: 500,
            print_timeout_ms: 1_000,
        }),
    };

    let (tx, mut rx) = mpsc::unbounded_channel();
    let mgr_probe = mgr.clone();
    let probe_key = key.clone();
    let probe_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        mgr_probe
            .probe(&DeviceProbeRequest {
                device_key: probe_key,
                transport: TransportKind::BtClassic,
                adapter: None,
                model: None,
                timeout_ms: Some(250),
                no_connect: false,
            })
            .await
    });

    let res = mgr.execute_job(&dispatch, &payload, Some(tx)).await;
    let probe_while_printing = probe_task.await.unwrap();

    assert_eq!(res.outcome, JobOutcome::Completed);
    assert_eq!(res.confirmed_pages, 2);
    assert_eq!(res.transmitted_pages, Some(2));
    assert_eq!(bt.open_count(&key), 0);
    assert!(bt.last_connect_opts(&key).unwrap().insecure_rfcomm);

    // Concurrent probe while printing must be rejected immediately with DeviceBusyPrinting.
    assert!(!probe_while_printing.ok);
    assert_eq!(
        probe_while_printing.error_code,
        Some(ErrorCode::DeviceBusyPrinting)
    );

    // Only one `ESC i S` (pre-check) was sent; NEVER send `ESC i S` during printing!
    let written = bt.written_bytes(&key);
    assert_eq!(&written[..3], &[0x1B, 0x69, 0x53]);
    assert!(!contains_subslice(&written[3..], &[0x1B, 0x69, 0x53]));

    let mut phases = Vec::new();
    while let Ok(p) = rx.try_recv() {
        phases.push(p.phase);
    }
    assert!(phases.contains(&JobPhase::PreCheckPassed));
    assert!(phases.contains(&JobPhase::WritingStarted));
    assert_eq!(
        phases
            .iter()
            .filter(|p| **p == JobPhase::PageConfirmed)
            .count(),
        2
    );

    // Mid-print disconnect on page 2 -> Uncertain with confirmed_pages = 1, transmitted_pages = 2.
    bt.push_read(&key, brother_status_frame(0x76, 24, 0x01, 0x00, 0x00, 0, 0));
    bt.push_read(&key, brother_status_frame(0x76, 24, 0x01, 0x06, 0x01, 0, 0));
    bt.push_read(&key, brother_status_frame(0x76, 24, 0x01, 0x01, 0x00, 0, 0));
    bt.push_read(&key, brother_status_frame(0x76, 24, 0x01, 0x06, 0x00, 0, 0));
    // Allow ESC i S (3B) + page 1 (1200B) + partial page 2 (100B), then disconnect.
    bt.set_write_rule(
        &key,
        Some(BtWriteRule::FailAfter {
            remaining_bytes: 3 + 1_200 + 100,
            err: ChannelError::Detached,
        }),
    );
    let mut dispatch2 = dispatch.clone();
    dispatch2.job_id = "job-bt-brother-2".into();
    let mid_err = mgr.execute_job(&dispatch2, &payload, None).await;
    assert_eq!(mid_err.outcome, JobOutcome::Uncertain);
    assert_eq!(mid_err.confirmed_pages, 1);
    assert_eq!(mid_err.transmitted_pages, Some(2));
    assert_eq!(mid_err.error_code, Some(ErrorCode::DeviceDetached));
    assert_eq!(bt.open_count(&key), 0);

    // Connect error mappings (pre-start failures with 0 print bytes sent).
    bt.set_write_rule(&key, None);
    for (idx, (err, expected_code, expected_busy)) in [
        (ChannelError::Detached, ErrorCode::DeviceDetached, false),
        (ChannelError::Busy, ErrorCode::DeviceBusyExternal, true),
        (ChannelError::Timeout, ErrorCode::DeviceTimeout, false),
        (
            ChannelError::PermissionDenied,
            ErrorCode::DeviceIoError,
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        bt.set_connect_error(&key, Some(err));
        let mut d = dispatch.clone();
        d.job_id = format!("job-bt-connect-err-{idx}");
        let r = mgr.execute_job(&d, &payload, None).await;
        assert_eq!(r.outcome, JobOutcome::PreStartFailed);
        assert_eq!(r.error_code, Some(expected_code));
        assert_eq!(r.busy, expected_busy);
        assert_eq!(r.confirmed_pages, 0);
        assert_eq!(bt.open_count(&key), 0);
    }
}

#[tokio::test]
async fn bt_epson_gen1_q_64b_probe_and_motion_only_job_with_split_and_garbage() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());
    let mut dev = MockBtDevice::epson_lw_c410(1);
    let f_probe = epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00);
    let mut noisy = vec![0x00, 0xFE, b'X'];
    noisy.extend_from_slice(&f_probe[..25]);
    dev.push_read(noisy);
    dev.push_read(f_probe[25..].to_vec());
    let key = bt.attach(dev);

    let mgr = make_bt_manager(usb, bt.clone());
    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::BtClassic,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe.ok);
    assert_eq!(probe.status_format, Some(RawStatusFormat::EpsonAsciiBdcSt));
    assert_eq!(probe.model_hint.as_deref(), Some("LW-C410"));
    assert_eq!(
        BASE64
            .decode(probe.raw_status_b64.as_deref().unwrap())
            .unwrap(),
        f_probe
    );
    assert_eq!(bt.written_bytes(&key), EPSON_Q_SINGLE);
    assert_eq!(bt.open_count(&key), 0);

    // Print job: Gen1 Q + StatusMotionOnly.
    bt.clear_written(&key);
    let f_pre = epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00);
    let f_mov = epson_ascii_bdc_st_frame(0x01, 0x00, 0x03, 0x00);
    let f_done = epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00);
    bt.push_read(&key, f_pre);
    // Coalesce moving + done in a single RFCOMM chunk to verify framing splits them cleanly.
    let mut coalesced = f_mov;
    coalesced.extend_from_slice(&f_done);
    bt.push_read(&key, coalesced);

    let payload = b"EPSON-GEN1-BT-GROUP".to_vec();
    let dispatch = JobDispatch {
        job_id: "job-epson-bt-q-1".into(),
        device_key: key.clone(),
        transport: TransportKind::BtClassic,
        adapter: "epson_labelworks".into(),
        model: "LW-C410".into(),
        payload_url: "/api/agent/jobs/job-epson-bt-q-1/payload".into(),
        payload_ticket: "t-q".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: Some(ExpectedMedia::Epson(ExpectedEpsonMedia {
            media_width_code: 0x03,
            media_type: 0x00,
            raw_fields: BTreeMap::new(),
        })),
        transport_plan: TransportPlan::EpsonBtClassic(EpsonBtClassicPlan {
            groups: vec![EpsonGroupPlan {
                offset: 0,
                len: payload.len(),
                expected_pages: 1,
            }],
            chunk_size: 1_024,
            status_protocol: EpsonBtStatusProtocol::Gen1Q,
            completion_mode: EpsonCompletionMode::StatusMotionOnly,
            post_connect_delay_ms: 0,
            pre_close_delay_ms: 0,
            status_timeout_ms: 500,
            completion_timeout_ms: 1_000,
        }),
    };

    let res = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(res.outcome, JobOutcome::Completed);
    assert_eq!(res.confirmed_pages, 1);
    assert_eq!(bt.open_count(&key), 0);

    // Exact wire order: Q single -> Q stream on -> group payload -> Q single (stream off); NO `!` reset!
    let mut expected_wire = Vec::new();
    expected_wire.extend_from_slice(&EPSON_Q_SINGLE);
    expected_wire.extend_from_slice(&EPSON_Q_STREAM_ON);
    expected_wire.extend_from_slice(&payload);
    expected_wire.extend_from_slice(&EPSON_Q_SINGLE);
    let written = bt.written_bytes(&key);
    assert_eq!(written, expected_wire);
    assert!(!contains_subslice(&written, &EPSON_SOFT_RESET_CMD));

    // Gen1 Q + PageCounter must be rejected pre-start.
    let mut bad_dispatch = dispatch.clone();
    bad_dispatch.job_id = "job-epson-bt-q-bad".into();
    if let TransportPlan::EpsonBtClassic(ref mut plan) = bad_dispatch.transport_plan {
        plan.completion_mode = EpsonCompletionMode::PageCounter;
    }
    let bad = mgr.execute_job(&bad_dispatch, &payload, None).await;
    assert_eq!(bad.outcome, JobOutcome::PreStartFailed);
    assert_eq!(bad.error_code, Some(ErrorCode::InvalidRequest));
}

#[tokio::test]
async fn bt_epson_gen2_i_92b_and_91b_dynamic_framing_and_mid_print_disconnect() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());
    let mut dev = MockBtDevice::epson_lw_c610(2);

    // Probe returns a 91B frame (declared=79, trailer omitted) split across 3 reads.
    let f_probe_91 = epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 0, false);
    assert_eq!(f_probe_91.len(), 91);
    dev.push_read(f_probe_91[..10].to_vec());
    dev.push_read(f_probe_91[10..40].to_vec());
    dev.push_read(f_probe_91[40..].to_vec());
    let key = bt.attach(dev);

    let mgr = make_bt_manager(usb, bt.clone());
    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::BtClassic,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe.ok);
    assert_eq!(probe.status_format, Some(RawStatusFormat::EpsonBdcSt2));
    assert_eq!(
        BASE64
            .decode(probe.raw_status_b64.as_deref().unwrap())
            .unwrap(),
        f_probe_91
    );
    assert_eq!(bt.open_count(&key), 0);

    // 2-group / 3-page job mixing 92B (with trailer) and 91B (without trailer) frames.
    bt.clear_written(&key);
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 10, true),
    );
    // Group 1 (2 pages): 92B frames -> moving PP=11, idle PP=12.
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x01, 0x00, 0x05, 0x00, 11, true),
    );
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 12, true),
    );
    // Group 2 (1 page): 91B frames -> moving PP=12, idle PP=13.
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x02, 0x00, 0x05, 0x00, 12, false),
    );
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 13, false),
    );

    let payload = [b"GRP1-DATA".as_slice(), b"GRP2-DATA".as_slice()].concat();
    let dispatch = JobDispatch {
        job_id: "job-epson-bt-i-1".into(),
        device_key: key.clone(),
        transport: TransportKind::BtClassic,
        adapter: "epson_labelworks".into(),
        model: "LW-C610".into(),
        payload_url: "/api/agent/jobs/job-epson-bt-i-1/payload".into(),
        payload_ticket: "t-i".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 3,
        expected_media: Some(ExpectedMedia::Epson(ExpectedEpsonMedia {
            media_width_code: 0x05,
            media_type: 0x00,
            raw_fields: BTreeMap::new(),
        })),
        transport_plan: TransportPlan::EpsonBtClassic(EpsonBtClassicPlan {
            groups: vec![
                EpsonGroupPlan {
                    offset: 0,
                    len: 9,
                    expected_pages: 2,
                },
                EpsonGroupPlan {
                    offset: 9,
                    len: 9,
                    expected_pages: 1,
                },
            ],
            chunk_size: 1_024,
            status_protocol: EpsonBtStatusProtocol::Gen2I,
            completion_mode: EpsonCompletionMode::PageCounter,
            post_connect_delay_ms: 0,
            pre_close_delay_ms: 0,
            status_timeout_ms: 500,
            completion_timeout_ms: 1_000,
        }),
    };

    let res = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(res.outcome, JobOutcome::Completed);
    assert_eq!(res.confirmed_pages, 3);
    assert_eq!(res.transmitted_pages, Some(3));
    assert_eq!(bt.open_count(&key), 0);

    let written = bt.written_bytes(&key);
    assert!(written.starts_with(&EPSON_I_SINGLE));
    assert!(contains_subslice(&written, &EPSON_I_STREAM_ON));
    assert!(written.ends_with(&EPSON_I_SINGLE));
    assert!(!contains_subslice(&written, &EPSON_SOFT_RESET_CMD));

    // Mid-print disconnect after group 1 completes -> Uncertain with confirmed_pages = 2, transmitted = 3.
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 0, true),
    );
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x01, 0x00, 0x05, 0x00, 1, true),
    );
    bt.push_read(
        &key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 2, true),
    );
    bt.push_read_step(&key, BtReadStep::Error(ChannelError::Detached));

    let mut dispatch2 = dispatch.clone();
    dispatch2.job_id = "job-epson-bt-i-2".into();
    let mid = mgr.execute_job(&dispatch2, &payload, None).await;
    assert_eq!(mid.outcome, JobOutcome::Uncertain);
    assert_eq!(mid.confirmed_pages, 2);
    assert_eq!(mid.transmitted_pages, Some(3));
    assert_eq!(mid.error_code, Some(ErrorCode::DeviceDetached));
    assert_eq!(bt.open_count(&key), 0);
}

#[tokio::test]
async fn usb_and_bt_classic_coexist_with_separate_entries_and_unsupported_bt_ops() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());

    // Attach LW-600P simultaneously on USB and Bluetooth Classic.
    let mut usb_lw600 = MockUsbDevice::epson_lw_700("SIM-600P");
    usb_lw600.summary.ieee1284_id = Some("MFG:EPSON;MDL:LW-600P;".into());
    usb_lw600.summary.product_string = Some("LW-600P".into());
    let usb_key = usb_lw600.summary.device_key.clone();
    usb.attach(usb_lw600);

    let mut bt_lw600 = MockBtDevice::epson_lw_600p(5);
    bt_lw600.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let bt_key = bt.attach(bt_lw600);

    let mgr = make_bt_manager(usb, bt.clone());
    let inv = mgr.inventory().await.unwrap();
    assert_eq!(inv.devices.len(), 2);

    let usb_rep = inv
        .devices
        .iter()
        .find(|d| d.transport == TransportKind::Usb)
        .unwrap();
    let bt_rep = inv
        .devices
        .iter()
        .find(|d| d.transport == TransportKind::BtClassic)
        .unwrap();
    assert_eq!(usb_rep.device_key, usb_key);
    assert_eq!(bt_rep.device_key, bt_key);
    assert_eq!(usb_rep.model.as_deref(), Some("LW-600P"));
    assert_eq!(bt_rep.model.as_deref(), Some("LW-600P"));
    assert!(bt_rep.online);
    let connects_before = bt.total_connects(&bt_key);

    // Both keys produce valid AgentEndpoint URIs.
    let ep_usb = AgentEndpoint::new("ag_dual", usb_rep.transport, &usb_rep.device_key).unwrap();
    let ep_bt = AgentEndpoint::new("ag_dual", bt_rep.transport, &bt_rep.device_key).unwrap();
    assert_ne!(ep_usb.to_string(), ep_bt.to_string());
    assert!(ep_bt.to_string().contains("/bt_classic/"));

    // Tape feed and persistent settings over BT Classic return UnsupportedOperation cleanly.
    let feed = mgr
        .tape_feed(&DeviceTapeFeedRequest {
            device_key: bt_key.clone(),
            transport: TransportKind::BtClassic,
            model: "LW-600P".into(),
            cut: false,
            status_length: 64,
            use_ownership_lock: false,
            ep0_recipient: None,
        })
        .await;
    assert!(!feed.ok);
    assert_eq!(feed.error_code, Some(ErrorCode::UnsupportedOperation));

    let settings = mgr
        .device_settings(&DeviceSettingsRequest {
            device_key: bt_key.clone(),
            transport: TransportKind::BtClassic,
            model: "LW-600P".into(),
            status_length: 64,
            use_ownership_lock: false,
            ep0_recipient: None,
            op: DeviceSettingsOp::Write {
                changes: vec![SettingChange {
                    item_id: 0x1012,
                    value: 1,
                }],
            },
        })
        .await;
    assert!(!settings.ok);
    assert_eq!(settings.error_code, Some(ErrorCode::UnsupportedOperation));
    assert_eq!(bt.total_connects(&bt_key), connects_before);

    // Older-platform catalog update without `bluetooth_classic` fields still preserves embedded BT rules.
    let store = CatalogStore::embedded();
    let mut legacy = store.current();
    for m in &mut legacy.models {
        m.bluetooth_classic = None;
    }
    legacy = legacy.with_computed_hash();
    store.apply_update(legacy.clone()).unwrap();
    assert_eq!(store.current_hash(), legacy.catalog_hash);
    assert!(
        store
            .current_for_discovery()
            .models
            .iter()
            .any(|m| m.model == "LW-C610" && m.bluetooth_classic.is_some())
    );
}

#[path = "bt_followup_tests.rs"]
mod followups;
