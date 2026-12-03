//! Mock USB session tests covering Brother next-generation QL2 (`brother_ql2` / `ql2-bson`):
//! identification, read-only status + DC1 media-chip probing, single/multi-page printing with
//! 10 KiB chunking and bidirectional notifications, media/capability mismatch rejection,
//! write/mid-print interruption (`Uncertain`), cancel (`661 * 0x00 + 1B 69 18`), and idle handle
//! release.

use super::*;
use crate::usb::mock::{BulkReadStep, BulkWriteRule, MockUsbBackend};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherQl2UsbPlan, ByteRange, DeviceCancelRequest, ExpectedBrotherQl2Media,
    ExpectedMedia, IdentificationConfidence, JobPhase, QL2_DC1_BSON_DOC_LEN, QL2_DC1_CMD1,
    QL2_DC1_CMD2, QL2_DC1_RESPONSE_LEN, QL2_DC1_RESULT_ERROR, QL2_DC1_RESULT_OK,
    QL2_INVALIDATE_BYTES, QL2_MEDIA_CHIP_REQUEST, QL2_SERIES_CODE, RawStatusFormat,
    ql2_cancel_command,
};
use tokio::sync::mpsc;

#[allow(clippy::too_many_arguments)]
fn ql2_32b_frame(
    model_code: u8,
    country_code: u8,
    ext_err: u8,
    err1: u8,
    err2: u8,
    media_width: u8,
    media_type: u8,
    mode_flags: u8,
    media_len: u8,
    state_type: u8,
    phase_type: u8,
    phase_number: u16,
    notif: u8,
    color_mode: u8,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = QL2_SERIES_CODE;
    f[4] = model_code;
    f[5] = country_code;
    f[7] = ext_err;
    f[8] = err1;
    f[9] = err2;
    f[10] = media_width;
    f[11] = media_type;
    f[15] = mode_flags;
    f[16] = 0x5F;
    f[17] = media_len;
    f[18] = state_type;
    f[19] = phase_type;
    let pn = phase_number.to_be_bytes();
    f[20] = pn[0];
    f[21] = pn[1];
    f[22] = notif;
    f[23] = 0x00;
    f[25] = color_mode;
    f
}

fn ql2_ready_frame(model_code: u8, width: u8, media_type: u8, length: u8) -> Vec<u8> {
    ql2_32b_frame(
        model_code, 0x30, 0, 0, 0, width, media_type, 0x01, length, 0x00, 0, 0, 0, 0x01,
    )
}

fn sample_dc1_chip_frame() -> Vec<u8> {
    let mut out = vec![0u8; QL2_DC1_RESPONSE_LEN];
    out[0] = QL2_DC1_CMD1;
    out[1] = QL2_DC1_CMD2;
    out[2] = QL2_DC1_RESULT_OK;
    out[3..5].copy_from_slice(&(QL2_DC1_BSON_DOC_LEN as u16).to_le_bytes());
    out[5..9].copy_from_slice(&(QL2_DC1_BSON_DOC_LEN as i32).to_le_bytes());
    out[9] = 0x05; // BSON Binary
    out[10] = b'1';
    out[11] = 0x00;
    out[12..16].copy_from_slice(&141_i32.to_le_bytes());
    out[16] = 0x00;
    out[QL2_DC1_RESPONSE_LEN - 1] = 0x00;
    out
}

fn ql2_dispatch(
    job_id: &str,
    key: &str,
    model: &str,
    payload: &[u8],
    pages: Vec<ByteRange>,
    expected: Option<ExpectedBrotherQl2Media>,
) -> JobDispatch {
    JobDispatch {
        job_id: job_id.into(),
        device_key: key.into(),
        transport: TransportKind::Usb,
        adapter: "brother_ql2".into(),
        model: model.into(),
        payload_url: "/p".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages: pages.len(),
        expected_media: expected.map(ExpectedMedia::BrotherQl2),
        transport_plan: TransportPlan::BrotherQl2Usb(BrotherQl2UsbPlan {
            pages,
            chunk_size: 10_240,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 1_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 2_000,
        }),
    }
}

#[tokio::test]
async fn brother_ql2_identifies_all_six_usb_models() {
    let backend = Arc::new(MockUsbBackend::new());
    let models = [
        (0x2227_u16, "QL-2010", "SN2010", Some("Brother QL-2010")),
        (0x2228, "QL-2110", "SN2110", None),
        (0x2229, "QL-2140NW", "SN2140", Some("Brother QL-2140NW")),
        (0x222A, "QL-2150NWB", "SN2150", Some("Brother QL-2150NWB")),
        (0x222B, "QL-4110", "SN4110", None),
        (0x222C, "QL-4150NWB", "SN4150", Some("Brother QL-4150NWB")),
    ];
    for (pid, _name, serial, mdl) in models {
        backend.attach(mock_brother_usb(pid, serial, None, mdl));
    }
    let mgr = make_manager(backend);
    let list = mgr.list_devices().await.unwrap();
    assert_eq!(list.len(), 6);
    for (pid, name, _serial, mdl) in models {
        let dev = list
            .iter()
            .find(|d| d.summary.pid == pid)
            .expect("ql2 model listed");
        assert_eq!(dev.adapter, "brother_ql2");
        assert_eq!(dev.catalog_model.as_ref().unwrap().model, name);
        let expected_conf = if mdl.is_some() {
            IdentificationConfidence::Confirmed
        } else {
            IdentificationConfidence::Candidate
        };
        assert_eq!(dev.confidence, expected_conf);
    }
}

#[tokio::test]
async fn brother_ql2_probe_reads_32b_status_and_split_dc1_media_chip_with_graceful_fallbacks() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x222A, "QL2PR01", None, Some("Brother QL-2150NWB"));
    let key = dev.summary.device_key.clone();
    let status_frame = ql2_ready_frame(0x35, 62, 0x0A, 0);
    let chip_frame = sample_dc1_chip_frame();
    // 1. Normal probe: 32B status + 159B DC1 media chip split across 3 USB packets (64 + 64 + 31).
    dev.push_bulk_read(status_frame.clone());
    dev.push_bulk_read(chip_frame[..64].to_vec());
    dev.push_bulk_read(chip_frame[64..128].to_vec());
    dev.push_bulk_read(chip_frame[128..].to_vec());
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let req = DeviceProbeRequest {
        device_key: key.clone(),
        transport: TransportKind::Usb,
        adapter: Some("brother_ql2".into()),
        model: Some("QL-2150NWB".into()),
        timeout_ms: Some(1_000),
        no_connect: false,
    };
    let probe = mgr.probe(&req).await;
    assert!(probe.ok, "{probe:?}");
    assert_eq!(probe.status_format, Some(RawStatusFormat::Brother32b));
    assert_eq!(probe.model_hint.as_deref(), Some("QL-2150NWB"));
    assert_eq!(probe.series_code, Some(QL2_SERIES_CODE));
    assert_eq!(probe.model_code, Some(0x35));
    assert_eq!(
        BASE64
            .decode(probe.raw_status_b64.as_deref().unwrap())
            .unwrap(),
        status_frame
    );
    assert_eq!(
        BASE64
            .decode(probe.raw_media_chip_b64.as_deref().unwrap())
            .unwrap(),
        chip_frame
    );
    let snap = snapshot(&backend, &key);
    assert!(!snap.opened, "USB handle must be released when idle");
    assert_eq!(
        snap.written_chunks,
        vec![vec![0x1B, 0x69, 0x53], QL2_MEDIA_CHIP_REQUEST.to_vec()]
    );

    // 2. DC1 error (`49 4C 01 00 00`) keeps 32B probe ok with `raw_media_chip_b64 = None`.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(status_frame.clone());
        d.push_bulk_read(vec![QL2_DC1_CMD1, QL2_DC1_CMD2, QL2_DC1_RESULT_ERROR, 0, 0]);
    });
    let probe_err_chip = mgr.probe(&req).await;
    assert!(probe_err_chip.ok);
    assert_eq!(probe_err_chip.raw_media_chip_b64, None);
    assert!(!snapshot(&backend, &key).opened);

    // 2b. DC1 timeout also keeps 32B probe ok with `raw_media_chip_b64 = None`.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(status_frame.clone());
        d.bulk_reads.push_back(BulkReadStep::Timeout);
    });
    let probe_timeout_chip = mgr.probe(&req).await;
    assert!(probe_timeout_chip.ok);
    assert_eq!(probe_timeout_chip.raw_media_chip_b64, None);
    assert!(!snapshot(&backend, &key).opened);

    // 3. No media loaded (`media_type == 0x00`) skips DC1 query entirely.
    let no_media = ql2_ready_frame(0x35, 0, 0x00, 0);
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(no_media);
    });
    let probe_no_media = mgr.probe(&req).await;
    assert!(probe_no_media.ok);
    assert_eq!(probe_no_media.raw_media_chip_b64, None);
    assert_eq!(
        snapshot(&backend, &key).written_chunks,
        vec![vec![0x1B, 0x69, 0x53]]
    );
    assert!(!snapshot(&backend, &key).opened);

    // 4. Invalid country_code (`!= 0x30`) is rejected.
    let bad_country = ql2_32b_frame(0x35, 0x31, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x00, 0, 0, 0, 0x01);
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(bad_country);
    });
    let bad_probe = mgr.probe(&req).await;
    assert!(!bad_probe.ok);
    assert_eq!(bad_probe.error_code, Some(ErrorCode::DeviceIoError));
    assert!(!snapshot(&backend, &key).opened);
}

#[tokio::test]
async fn brother_ql2_single_page_10kib_chunks_phase_0014_notifications_and_no_midprint_esc_i_s() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x2228, "QL2P1", None, Some("Brother QL-2110"));
    let key = dev.summary.device_key.clone();
    // Pre-check reply -> PhaseChange(0x01, 0x0014) -> CoolingStarted/Finished -> WaitingForCutting/Finished -> PrintingCompleted -> WaitingToReceive.
    dev.push_bulk_read(ql2_ready_frame(0x33, 62, 0x0A, 0));
    dev.push_bulk_read(ql2_32b_frame(
        0x33, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x06, 0x01, 0x0014, 0x00, 0x01,
    ));
    dev.push_bulk_read(ql2_32b_frame(
        0x33, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x05, 0x01, 0x0014, 0x03, 0x01,
    ));
    dev.push_bulk_read(ql2_32b_frame(
        0x33, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x05, 0x01, 0x0014, 0x04, 0x01,
    ));
    dev.push_bulk_read(ql2_32b_frame(
        0x33, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x05, 0x01, 0x0014, 0x0B, 0x01,
    ));
    dev.push_bulk_read(ql2_32b_frame(
        0x33, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x05, 0x01, 0x0014, 0x0C, 0x01,
    ));
    dev.push_bulk_read(ql2_32b_frame(
        0x33, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x01, 0x00, 0x0000, 0x00, 0x01,
    ));
    dev.push_bulk_read(ql2_32b_frame(
        0x33, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x06, 0x00, 0x0000, 0x00, 0x01,
    ));
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    // > 20 KiB payload so 10 KiB chunking produces exactly 3 writes: 10240 + 10240 + 4520.
    let mut payload = vec![0x55u8; 25_000];
    payload[..QL2_INVALIDATE_BYTES].fill(0x00);
    payload[QL2_INVALIDATE_BYTES] = 0x1B;
    payload[QL2_INVALIDATE_BYTES + 1] = 0x40;
    let pages = vec![ByteRange {
        offset: 0,
        len: payload.len(),
    }];
    let expected = ExpectedBrotherQl2Media {
        series_code: QL2_SERIES_CODE,
        model_code: 0x33,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color: false,
        require_mode9: true,
        expected_color_mode_code: None,
    };

    let (ptx, mut prx) = mpsc::unbounded_channel();
    let res = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-1",
                &key,
                "QL-2110",
                &payload,
                pages,
                Some(expected),
            ),
            &payload,
            Some(ptx),
        )
        .await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 1);
    assert_eq!(res.transmitted_pages, Some(1));
    assert!(res.final_raw_status_b64.is_some());

    let mut phases = Vec::new();
    while let Ok(p) = prx.try_recv() {
        phases.push(p.phase);
    }
    assert!(phases.contains(&JobPhase::PreCheckPassed));
    assert!(phases.contains(&JobPhase::WritingStarted));
    assert!(phases.contains(&JobPhase::WaitingHardware));
    assert!(phases.contains(&JobPhase::PageConfirmed));

    let snap = snapshot(&backend, &key);
    assert!(!snap.opened, "USB handle must be released after job");
    // Write 0 is the single pre-start `ESC i S`; writes 1..=3 are the 10 KiB payload chunks.
    assert_eq!(snap.written_chunks.len(), 4);
    assert_eq!(snap.written_chunks[0], vec![0x1B, 0x69, 0x53]);
    assert_eq!(snap.written_chunks[1].len(), 10_240);
    assert_eq!(snap.written_chunks[2].len(), 10_240);
    assert_eq!(snap.written_chunks[3].len(), 4_520);
    let esc_i_s_count = snap
        .written_chunks
        .iter()
        .filter(|w| w.as_slice() == [0x1B, 0x69, 0x53])
        .count();
    assert_eq!(esc_i_s_count, 1, "ESC i S must never be sent mid-print");
}

#[tokio::test]
async fn brother_ql2_multi_page_print_completes_without_midprint_status_queries() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x222C, "QL2MP1", None, Some("Brother QL-4150NWB"));
    let key = dev.summary.device_key.clone();
    dev.push_bulk_read(ql2_ready_frame(0x37, 104, 0x4A, 0));
    for _ in 0..2 {
        dev.push_bulk_read(ql2_32b_frame(
            0x37, 0x30, 0, 0, 0, 104, 0x4A, 0x01, 0, 0x06, 0x01, 0x0000, 0, 0x01,
        ));
        dev.push_bulk_read(ql2_32b_frame(
            0x37, 0x30, 0, 0, 0, 104, 0x4A, 0x01, 0, 0x01, 0x00, 0x0000, 0, 0x01,
        ));
        dev.push_bulk_read(ql2_32b_frame(
            0x37, 0x30, 0, 0, 0, 104, 0x4A, 0x01, 0, 0x06, 0x00, 0x0000, 0, 0x01,
        ));
    }
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let payload = [b"QL2-PAGE-1".as_slice(), b"QL2-PAGE-2".as_slice()].concat();
    let pages = vec![
        ByteRange { offset: 0, len: 10 },
        ByteRange {
            offset: 10,
            len: 10,
        },
    ];
    let expected = ExpectedBrotherQl2Media {
        series_code: QL2_SERIES_CODE,
        model_code: 0x37,
        media_type: 0x0A,
        media_width_code: 104,
        media_length_code: 0,
        require_two_color: false,
        require_mode9: true,
        expected_color_mode_code: None,
    };
    let res = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-mp",
                &key,
                "QL-4150NWB",
                &payload,
                pages,
                Some(expected),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 2);
    assert_eq!(res.transmitted_pages, Some(2));

    let snap = snapshot(&backend, &key);
    assert!(!snap.opened);
    assert_eq!(
        snap.written_chunks,
        vec![
            vec![0x1B, 0x69, 0x53],
            b"QL2-PAGE-1".to_vec(),
            b"QL2-PAGE-2".to_vec(),
        ]
    );
}

#[tokio::test]
async fn brother_ql2_pre_start_failures_write_zero_print_bytes() {
    let backend = Arc::new(MockUsbBackend::new());
    let dev = mock_brother_usb(0x222A, "QL2PRE", None, Some("Brother QL-2150NWB"));
    let key = dev.summary.device_key.clone();
    backend.attach(dev);
    let mgr = make_manager(backend.clone());

    let payload = b"QL2-DATA".to_vec();
    let pages = vec![ByteRange {
        offset: 0,
        len: payload.len(),
    }];
    let exp_mono = ExpectedBrotherQl2Media {
        series_code: QL2_SERIES_CODE,
        model_code: 0x35,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color: false,
        require_mode9: true,
        expected_color_mode_code: None,
    };

    // 1. Loaded roll width mismatch (29 mm instead of 62 mm) -> MediaChanged.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ql2_ready_frame(0x35, 29, 0x0A, 0));
    });
    let r1 = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-p1",
                &key,
                "QL-2150NWB",
                &payload,
                pages.clone(),
                Some(exp_mono.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r1.outcome, JobOutcome::PreStartFailed);
    assert!(!r1.busy);
    assert_eq!(r1.error_code, Some(ErrorCode::MediaChanged));
    assert_eq!(
        snapshot(&backend, &key).written_chunks,
        vec![vec![0x1B, 0x69, 0x53]]
    );
    assert!(!snapshot(&backend, &key).opened);

    // 2. Two-color job on monochrome roll (`color_mode = 0x01`) -> MediaChanged.
    let mut exp_bicolor = exp_mono.clone();
    exp_bicolor.require_two_color = true;
    exp_bicolor.require_mode9 = false;
    exp_bicolor.expected_color_mode_code = Some(0x81);
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ql2_ready_frame(0x35, 62, 0x0A, 0));
    });
    let r2 = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-p2",
                &key,
                "QL-2150NWB",
                &payload,
                pages.clone(),
                Some(exp_bicolor.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r2.outcome, JobOutcome::PreStartFailed);
    assert_eq!(r2.error_code, Some(ErrorCode::MediaChanged));
    assert_eq!(
        snapshot(&backend, &key).written_chunks,
        vec![vec![0x1B, 0x69, 0x53]]
    );

    // 2b. Two-color job expecting 0x81 swapped to unspecified 0x00 roll -> MediaChanged (0 print bytes).
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ql2_32b_frame(
            0x35, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x00, 0, 0, 0, 0x00,
        ));
    });
    let r2b = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-p2b",
                &key,
                "QL-2150NWB",
                &payload,
                pages.clone(),
                Some(exp_bicolor),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r2b.outcome, JobOutcome::PreStartFailed);
    assert_eq!(r2b.error_code, Some(ErrorCode::MediaChanged));
    assert_eq!(r2b.message.as_deref(), Some("未装黑红卷"));
    assert_eq!(
        snapshot(&backend, &key).written_chunks,
        vec![vec![0x1B, 0x69, 0x53]]
    );

    // 3. Mode 9 required when status byte 15 bit 0 is clear -> PreStartFailed.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ql2_32b_frame(
            0x35, 0x30, 0, 0, 0, 62, 0x0A, 0x00, 0, 0x00, 0, 0, 0, 0x01,
        ));
    });
    let r3 = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-p3",
                &key,
                "QL-2150NWB",
                &payload,
                pages.clone(),
                Some(exp_mono.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r3.outcome, JobOutcome::PreStartFailed);
    assert_eq!(r3.error_code, Some(ErrorCode::DeviceErrorState));

    // 4. Transient busy (`error_1 = 0x10` in use) -> PreStartFailed with `busy = true`.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ql2_32b_frame(
            0x35, 0x30, 0, 0x10, 0, 62, 0x0A, 0x01, 0, 0x00, 0, 0, 0, 0x01,
        ));
    });
    let r4 = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-p4",
                &key,
                "QL-2150NWB",
                &payload,
                pages.clone(),
                Some(exp_mono.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r4.outcome, JobOutcome::PreStartFailed);
    assert!(r4.busy);
    assert_eq!(r4.error_code, Some(ErrorCode::DeviceBusyExternal));

    // 5. Extended error (`byte[7] = 0x23`) -> PreStartFailed with `busy = false`.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ql2_32b_frame(
            0x35, 0x30, 0x23, 0, 0, 62, 0x0A, 0x01, 0, 0x00, 0, 0, 0, 0x01,
        ));
    });
    let r5 = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-p5",
                &key,
                "QL-2150NWB",
                &payload,
                pages,
                Some(exp_mono),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r5.outcome, JobOutcome::PreStartFailed);
    assert!(!r5.busy);
    assert_eq!(r5.error_code, Some(ErrorCode::DeviceErrorState));
    assert!(!snapshot(&backend, &key).opened);
}

#[tokio::test]
async fn brother_ql2_mid_print_write_detach_cover_open_and_empty_roll_yield_uncertain() {
    let backend = Arc::new(MockUsbBackend::new());
    let dev = mock_brother_usb(0x2227, "QL2MID", None, Some("Brother QL-2010"));
    let key = dev.summary.device_key.clone();
    backend.attach(dev);
    let mgr = make_manager(backend.clone());

    let payload = [b"P1-BYTES".as_slice(), b"P2-BYTES".as_slice()].concat();
    let pages = vec![
        ByteRange { offset: 0, len: 8 },
        ByteRange { offset: 8, len: 8 },
    ];
    let exp = ExpectedBrotherQl2Media {
        series_code: QL2_SERIES_CODE,
        model_code: 0x32,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color: false,
        require_mode9: true,
        expected_color_mode_code: None,
    };

    // 1. Page 1 completes, Page 2 write detaches -> Uncertain(confirmed=1, transmitted=2).
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.bulk_writes.clear();
        d.push_bulk_read(ql2_ready_frame(0x32, 62, 0x0A, 0));
        d.push_bulk_read(ql2_32b_frame(
            0x32, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x06, 0x01, 0x0014, 0, 0x01,
        ));
        d.push_bulk_read(ql2_32b_frame(
            0x32, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x01, 0x00, 0x0000, 0, 0x01,
        ));
        d.push_bulk_read(ql2_32b_frame(
            0x32, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x06, 0x00, 0x0000, 0, 0x01,
        ));
        d.bulk_writes.push_back(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        }); // ESC i S
        d.bulk_writes.push_back(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        }); // Page 1
        d.bulk_writes.push_back(BulkWriteRule::Detached); // Page 2
    });
    let r1 = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-m1",
                &key,
                "QL-2010",
                &payload,
                pages.clone(),
                Some(exp.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r1.outcome, JobOutcome::Uncertain);
    assert_eq!(r1.confirmed_pages, 1);
    assert_eq!(r1.transmitted_pages, Some(2));
    assert_eq!(r1.error_code, Some(ErrorCode::DeviceDetached));
    assert!(!snapshot(&backend, &key).opened);

    // 2. CoverOpened notification (`0x05 / 0x01`) mid-print -> Uncertain(confirmed=0).
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.bulk_writes.clear();
        d.push_bulk_read(ql2_ready_frame(0x32, 62, 0x0A, 0));
        d.push_bulk_read(ql2_32b_frame(
            0x32, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x05, 0x01, 0x0000, 0x01, 0x01,
        ));
    });
    let r2 = mgr
        .execute_job(
            &ql2_dispatch(
                "job-ql2-m2",
                &key,
                "QL-2010",
                &payload,
                pages.clone(),
                Some(exp.clone()),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(r2.outcome, JobOutcome::Uncertain);
    assert_eq!(r2.confirmed_pages, 0);
    assert_eq!(r2.error_code, Some(ErrorCode::DeviceErrorState));
    assert!(!snapshot(&backend, &key).opened);

    // 3. Media depleted (`media_type == 0x00`) on completion frame -> Uncertain(confirmed=0).
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.written_chunks.clear();
        d.push_bulk_read(ql2_ready_frame(0x32, 62, 0x0A, 0));
        d.push_bulk_read(ql2_32b_frame(
            0x32, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x06, 0x01, 0x0000, 0, 0x01,
        ));
        d.push_bulk_read(ql2_32b_frame(
            0x32, 0x30, 0, 0, 0, 62, 0x0A, 0x01, 0, 0x01, 0x00, 0x0000, 0, 0x01,
        ));
        d.push_bulk_read(ql2_32b_frame(
            0x32, 0x30, 0, 0, 0, 0, 0x00, 0x01, 0, 0x06, 0x00, 0x0000, 0, 0x01,
        ));
    });
    let r3 = mgr
        .execute_job(
            &ql2_dispatch("job-ql2-m3", &key, "QL-2010", &payload, pages, Some(exp)),
            &payload,
            None,
        )
        .await;
    assert_eq!(r3.outcome, JobOutcome::Uncertain);
    assert_eq!(r3.confirmed_pages, 0);
    assert_eq!(r3.error_code, Some(ErrorCode::DeviceErrorState));
    assert!(!snapshot(&backend, &key).opened);
}

#[tokio::test]
async fn brother_ql2_cancel_sends_official_664_byte_sequence_and_rejects_invalid_targets() {
    let backend = Arc::new(MockUsbBackend::new());
    let ql2_dev = mock_brother_usb(0x222B, "QL2CAN1", None, Some("Brother QL-4110"));
    let ql2_key = ql2_dev.summary.device_key.clone();
    let ql1_dev = mock_brother_usb(0x209B, "QL1CAN1", None, Some("QL-800"));
    let ql1_key = ql1_dev.summary.device_key.clone();
    backend.attach(ql2_dev);
    backend.attach(ql1_dev);

    let mgr = make_manager(backend.clone());
    // 1. USB QL2 cancel succeeds and writes exact `661 * 0x00 + 1B 69 18`.
    let res = mgr
        .cancel_device(&DeviceCancelRequest {
            device_key: ql2_key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-4110".into()),
            timeout_ms: Some(1_000),
        })
        .await;
    assert!(res.ok, "{res:?}");
    let snap = snapshot(&backend, &ql2_key);
    assert!(!snap.opened, "USB handle must be closed after cancel");
    assert_eq!(snap.written_chunks, vec![ql2_cancel_command()]);

    // 2. Non-USB transport is rejected.
    let bt_res = mgr
        .cancel_device(&DeviceCancelRequest {
            device_key: ql2_key.clone(),
            transport: TransportKind::BtClassic,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-4110".into()),
            timeout_ms: Some(1_000),
        })
        .await;
    assert!(!bt_res.ok);
    assert_eq!(bt_res.error_code, Some(ErrorCode::UnsupportedOperation));

    // 3. Non-QL2 Brother device (QL-800) is rejected with 0 bytes written.
    let wrong_res = mgr
        .cancel_device(&DeviceCancelRequest {
            device_key: ql1_key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-800".into()),
            timeout_ms: Some(1_000),
        })
        .await;
    assert!(!wrong_res.ok);
    assert_eq!(wrong_res.error_code, Some(ErrorCode::UnsupportedOperation));
    assert!(snapshot(&backend, &ql1_key).written_chunks.is_empty());

    // 4. Busy device slot rejects cancel cleanly.
    let slot = mgr.slot_for(TransportKind::Usb, &ql2_key);
    let _hold = slot.lock.lock().await;
    let busy_res = mgr
        .cancel_device(&DeviceCancelRequest {
            device_key: ql2_key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-4110".into()),
            timeout_ms: Some(1_000),
        })
        .await;
    assert!(!busy_res.ok);
    assert_eq!(busy_res.error_code, Some(ErrorCode::DeviceBusyExternal));
}
