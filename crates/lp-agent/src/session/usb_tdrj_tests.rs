//! Mock USB session tests for Brother TD / RJ (`brother_tdrj` / `td-g-2000`, `td-g-modern`,
//! `rj-g`).

use super::{brother_32b_frame, make_manager, mock_brother_usb, sha256_hex, snapshot};
use crate::usb::mock::{BulkReadStep, BulkWriteRule, MockUsbBackend};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherTdRjUsbPlan, ByteRange, DeviceProbeRequest, ErrorCode,
    ExpectedBrotherTdRjMedia, ExpectedMedia, IdentificationConfidence, JobDispatch, JobOutcome,
    JobPhase, TransportKind, TransportPlan,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

fn tdrj_dispatch(
    job_id: &str,
    device_key: &str,
    model: &str,
    payload: &[u8],
    pages: Vec<ByteRange>,
    job_trailer: Option<ByteRange>,
    expected: Option<ExpectedBrotherTdRjMedia>,
) -> JobDispatch {
    let total_pages = pages.len();
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        adapter: "brother_tdrj".into(),
        model: model.into(),
        payload_url: "https://labels.example.test/api/agent/jobs/tdrj/payload".into(),
        payload_ticket: "ticket-tdrj".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages,
        expected_media: expected.map(ExpectedMedia::BrotherTdRj),
        transport_plan: TransportPlan::BrotherTdRjUsb(BrotherTdRjUsbPlan {
            pages,
            job_trailer,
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
async fn tdrj_shared_pid_and_dual_dpi_disambiguation_and_split_dirty_probe() {
    let backend = Arc::new(MockUsbBackend::new());

    // 1. Colliding PID 0x224A (PT-E720BT vs RJ-2131) without MDL -> Candidate, resolved to
    //    RJ-2131 via split + dirty-byte 32B `ESC i S` reply.
    let mut rj = mock_brother_usb(0x224A, "RJ2131-1", None, None);
    let rj_key = rj.summary.device_key.clone();
    let rj_frame = brother_32b_frame(0x37, 0x4C, 0x30, 0, 0, 0, 0x00, 0, 0x00, 0, 0);
    let mut dirty = vec![0xAA, 0xBB, 0x80, 0x00];
    dirty.extend_from_slice(&rj_frame[..10]);
    rj.push_bulk_read(dirty);
    rj.push_bulk_read(rj_frame[10..].to_vec());
    backend.attach(rj);

    // 2. Dual-DPI TD-2350D reporting bare `MDL:TD-2350D` -> Candidate, resolved to 300 dpi
    //    (0x35/0x63) with regional country code 0x32.
    let mut td2350 = mock_brother_usb(0x220D, "TD2350-1", Some("TD-2350D"), Some("TD-2350D"));
    let td_key = td2350.summary.device_key.clone();
    let td_frame = brother_32b_frame(0x35, 0x63, 0x32, 0, 0, 0, 0x00, 0, 0x00, 0, 0);
    td2350.push_bulk_read(td_frame);
    backend.attach(td2350);

    let mgr = make_manager(backend.clone());
    let devs = mgr.list_devices().await.unwrap();
    let d_rj = devs
        .iter()
        .find(|d| d.summary.device_key == rj_key)
        .unwrap();
    assert_eq!(d_rj.confidence, IdentificationConfidence::Candidate);
    assert!(d_rj.catalog_model.is_none());

    let d_td = devs
        .iter()
        .find(|d| d.summary.device_key == td_key)
        .unwrap();
    assert_eq!(d_td.adapter, "brother_tdrj");
    assert_eq!(d_td.confidence, IdentificationConfidence::Candidate);
    assert!(d_td.catalog_model.is_none());

    let p_rj = mgr
        .probe(&DeviceProbeRequest {
            device_key: rj_key.clone(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(p_rj.ok, "{p_rj:?}");
    assert_eq!(p_rj.model_hint.as_deref(), Some("RJ-2131"));
    assert_eq!(p_rj.series_code, Some(0x37));
    assert_eq!(p_rj.model_code, Some(0x4C));
    assert!(!snapshot(&backend, &rj_key).opened);

    let p_td = mgr
        .probe(&DeviceProbeRequest {
            device_key: td_key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_tdrj".into()),
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(p_td.ok, "{p_td:?}");
    assert_eq!(p_td.model_hint.as_deref(), Some("TD-2350D (300 dpi)"));
    assert_eq!(p_td.series_code, Some(0x35));
    assert_eq!(p_td.model_code, Some(0x63));
    assert!(!snapshot(&backend, &td_key).opened);
}

#[tokio::test(start_paused = true)]
async fn tdrj_multipage_peeler_trailer_and_td2000_no_trailer_and_errors() {
    let backend = Arc::new(MockUsbBackend::new());

    // 1. TD-4550DNWB (`td-g-modern`, country 0x32, `media_type == 0x00` power-on ready)
    //    with 2 pages + `ESC i a FF` job trailer.
    let mut td = mock_brother_usb(
        0x20BA,
        "TD4550-1",
        Some("TD-4550DNWB"),
        Some("TD-4550DNWBFC"),
    );
    let td_key = td.summary.device_key.clone();
    let ready_00 = brother_32b_frame(0x35, 0x42, 0x32, 0, 0, 0, 0x00, 0, 0x00, 0, 0);
    let printing = brother_32b_frame(0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x06, 0x01, 0);
    let done = brother_32b_frame(0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x01, 0, 0);
    let peel_wait = brother_32b_frame(0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x05, 0, 0x05);
    let waiting = brother_32b_frame(0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x06, 0, 0);
    let busy_peel = brother_32b_frame(0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x00, 0, 0x05);
    let cover_notif = brother_32b_frame(0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x05, 0, 0x01);

    // Job 1 (2 pages + trailer): pre-check + page1 (delayed + peel wait) + page2.
    td.push_bulk_read(ready_00.clone());
    td.bulk_reads.push_back(BulkReadStep::Bytes {
        data: printing.clone(),
        delay: Duration::from_millis(45),
    });
    td.push_bulk_read(done.clone());
    td.push_bulk_read(peel_wait);
    td.push_bulk_read(waiting.clone());
    td.push_bulk_read(printing.clone());
    td.push_bulk_read(done.clone());
    td.push_bulk_read(waiting.clone());

    // Job 2 (pre-start busy: waiting peel).
    td.push_bulk_read(busy_peel);

    // Job 3 (mid-print cover open on page 2 -> must NOT write trailer).
    td.push_bulk_read(ready_00);
    td.push_bulk_read(printing);
    td.push_bulk_read(done);
    td.push_bulk_read(waiting);
    td.push_bulk_read(cover_notif);
    backend.attach(td);

    // 2. TD-2020 (`td-g-2000`, no job trailer).
    let mut td2020 = mock_brother_usb(0x2055, "TD2020-1", Some("TD-2020"), Some("TD-2020A"));
    let td2020_key = td2020.summary.device_key.clone();
    td2020.push_bulk_read(brother_32b_frame(
        0x35, 0x33, 0x30, 0, 0, 0, 0x00, 0, 0x00, 0, 0,
    ));
    td2020.push_bulk_read(brother_32b_frame(
        0x35, 0x33, 0x30, 0, 0, 0, 0x4A, 0, 0x06, 0x01, 0,
    ));
    td2020.push_bulk_read(brother_32b_frame(
        0x35, 0x33, 0x30, 0, 0, 0, 0x4A, 0, 0x01, 0, 0,
    ));
    td2020.push_bulk_read(brother_32b_frame(
        0x35, 0x33, 0x30, 0, 0, 0, 0x4A, 0, 0x06, 0, 0,
    ));
    backend.attach(td2020);

    let mgr = make_manager(backend.clone());
    let mut payload = b"TDRJ_PAGE_1_DATA_TDRJ_PAGE_2_DATA_".to_vec();
    let trailer_offset = payload.len();
    payload.extend_from_slice(&[0x1B, 0x69, 0x61, 0xFF]);
    let pages = vec![
        ByteRange { offset: 0, len: 17 },
        ByteRange {
            offset: 17,
            len: 17,
        },
    ];
    let trailer = Some(ByteRange {
        offset: trailer_offset,
        len: 4,
    });
    let exp = Some(ExpectedBrotherTdRjMedia {
        series_code: 0x35,
        model_code: 0x42,
    });

    let (tx, mut rx) = mpsc::unbounded_channel();
    let mgr_probe = mgr.clone();
    let key_probe = td_key.clone();
    let probe_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        mgr_probe
            .probe(&DeviceProbeRequest {
                device_key: key_probe,
                transport: TransportKind::Usb,
                adapter: Some("brother_tdrj".into()),
                model: None,
                timeout_ms: Some(250),
                no_connect: false,
            })
            .await
    });

    let res = mgr
        .execute_job(
            &tdrj_dispatch(
                "job-td-1",
                &td_key,
                "TD-4550DNWB",
                &payload,
                pages.clone(),
                trailer,
                exp.clone(),
            ),
            &payload,
            Some(tx),
        )
        .await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 2);
    assert_eq!(res.transmitted_pages, Some(2));
    assert_eq!(
        probe_task.await.unwrap().error_code,
        Some(ErrorCode::DeviceBusyPrinting)
    );

    let mut phases = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        phases.push(ev.phase);
    }
    assert!(phases.contains(&JobPhase::WaitingHardware));

    let snap = snapshot(&backend, &td_key);
    assert!(!snap.opened);
    assert_eq!(
        snap.written_chunks.last().map(Vec::as_slice),
        Some(&[0x1B, 0x69, 0x61, 0xFF][..])
    );

    // Job 2: pre-start busy.
    let busy = mgr
        .execute_job(
            &tdrj_dispatch(
                "job-td-2",
                &td_key,
                "TD-4550DNWB",
                &payload,
                pages.clone(),
                trailer,
                exp.clone(),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(busy.outcome, JobOutcome::PreStartFailed);
    assert!(busy.busy);
    assert_eq!(busy.error_code, Some(ErrorCode::DeviceBusyExternal));

    // Job 3: mid-print cover open on page 2 -> Uncertain, NO trailer written after failure.
    let writes_before = snapshot(&backend, &td_key).written_chunks.len();
    let mid = mgr
        .execute_job(
            &tdrj_dispatch(
                "job-td-3",
                &td_key,
                "TD-4550DNWB",
                &payload,
                pages.clone(),
                trailer,
                exp.clone(),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(mid.outcome, JobOutcome::Uncertain);
    assert_eq!(mid.confirmed_pages, 1);
    assert_eq!(mid.transmitted_pages, Some(2));
    assert_eq!(mid.error_code, Some(ErrorCode::DeviceErrorState));
    let snap_after = snapshot(&backend, &td_key);
    assert!(!snap_after.opened);
    assert!(
        !snap_after.written_chunks[writes_before..]
            .iter()
            .any(|c| c.as_slice() == [0x1B, 0x69, 0x61, 0xFF])
    );

    // Job 4: mid-print write detach on page 2 -> Uncertain DeviceDetached, NO trailer written.
    let writes_before_detach = snapshot(&backend, &td_key).written_chunks.len();
    backend.with_device(&td_key, |d| {
        d.bulk_reads.clear();
        d.bulk_writes.clear();
        d.push_bulk_read(brother_32b_frame(
            0x35, 0x42, 0x32, 0, 0, 0, 0x00, 0, 0x00, 0, 0,
        ));
        d.push_bulk_read(brother_32b_frame(
            0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x06, 0x01, 0,
        ));
        d.push_bulk_read(brother_32b_frame(
            0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x01, 0, 0,
        ));
        d.push_bulk_read(brother_32b_frame(
            0x35, 0x42, 0x32, 0, 0, 0, 0x4B, 0, 0x06, 0, 0,
        ));
        // ESC i S + 1 chunk for 17-byte page 1 (chunk min step = 64) = 2 accepts, then detach on page 2.
        d.bulk_writes.push_back(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        });
        d.bulk_writes.push_back(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        });
        d.bulk_writes.push_back(BulkWriteRule::Detached);
    });
    let det = mgr
        .execute_job(
            &tdrj_dispatch(
                "job-td-4",
                &td_key,
                "TD-4550DNWB",
                &payload,
                pages,
                trailer,
                exp,
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(det.outcome, JobOutcome::Uncertain);
    assert_eq!(det.confirmed_pages, 1);
    assert_eq!(det.transmitted_pages, Some(2));
    assert_eq!(det.error_code, Some(ErrorCode::DeviceDetached));
    let snap_detach = snapshot(&backend, &td_key);
    assert!(!snap_detach.opened);
    assert!(
        !snap_detach.written_chunks[writes_before_detach..]
            .iter()
            .any(|c| c.as_slice() == [0x1B, 0x69, 0x61, 0xFF])
    );

    // TD-2020 (no trailer).
    let td2020_payload = b"TD2020_SINGLE_PAGE".to_vec();
    let r2020 = mgr
        .execute_job(
            &tdrj_dispatch(
                "job-td2020-1",
                &td2020_key,
                "TD-2020",
                &td2020_payload,
                vec![ByteRange {
                    offset: 0,
                    len: td2020_payload.len(),
                }],
                None,
                None,
            ),
            &td2020_payload,
            None,
        )
        .await;
    assert_eq!(r2020.outcome, JobOutcome::Completed, "{r2020:?}");
    let snap2020 = snapshot(&backend, &td2020_key);
    assert!(!snap2020.opened);
    assert!(
        !snap2020
            .written_chunks
            .iter()
            .any(|c| c.as_slice() == [0x1B, 0x69, 0x61, 0xFF])
    );
}
