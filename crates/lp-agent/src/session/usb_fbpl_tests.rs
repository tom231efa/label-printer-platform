//! Mock USB session tests for Brother Series `0x43` FBPL (`brother_fbpl` / `fbpl-series43`).

use super::{make_manager, mock_brother_usb, sha256_hex, snapshot};
use crate::{
    session::encode_b64,
    usb::mock::{BulkReadStep, BulkWriteRule, MockUsbBackend},
};
use lp_agent_proto::{
    BrotherFbplUsbPlan, DeviceProbeRequest, ErrorCode, ExpectedBrotherTdRjMedia, ExpectedMedia,
    IdentificationConfidence, JobDispatch, JobOutcome, JobPhase, RawStatusFormat, TransportKind,
    TransportPlan,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

fn fbpl_frame(b1: u8, b2: u8, b3: u8, b4: u8) -> Vec<u8> {
    vec![0x02, b1, b2, b3, b4, 0x03, 0x0D, 0x0A]
}

fn fbpl_dispatch(
    job_id: &str,
    device_key: &str,
    model: &str,
    payload: &[u8],
    total_pages: usize,
    completion_timeout_ms: u64,
) -> JobDispatch {
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        adapter: "brother_fbpl".into(),
        model: model.into(),
        payload_url: "https://labels.example.test/api/agent/jobs/fbpl/payload".into(),
        payload_ticket: "ticket-fbpl".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages,
        expected_media: None,
        transport_plan: TransportPlan::BrotherFbplUsb(BrotherFbplUsbPlan {
            data: None,
            chunk_size: 16,
            verify_model_on_precheck: true,
            status_timeout_ms: 250,
            write_timeout_ms: 400,
            completion_timeout_ms,
        }),
    }
}

#[tokio::test]
async fn fbpl_identification_probe_split_dirty_tilde_t_and_idle_release() {
    let backend = Arc::new(MockUsbBackend::new());

    // 1. Longest-token MDL match (`TD-4650TNWBR` wins over `TD-4650TNWB`), probe with stale +
    //    dirty bytes + split 8B `<ESC>!S` + `~!T` reply.
    let mut r_dev = mock_brother_usb(
        0x20CA,
        "FBPL-R1",
        Some("Brother TD-4650TNWBR"),
        Some("Brother TD-4650TNWBR"),
    );
    let r_key = r_dev.summary.device_key.clone();
    let normal = fbpl_frame(0x40, 0x40, 0x40, 0x40);
    r_dev.push_stale_bulk_read(fbpl_frame(0x50, 0x40, 0x40, 0x40));
    let mut dirty_p1 = vec![0x99, 0x00, 0x02, 0xFF];
    dirty_p1.extend_from_slice(&normal[..4]);
    r_dev.push_bulk_read(dirty_p1);
    r_dev.push_bulk_read(normal[4..].to_vec());
    r_dev.push_bulk_read(b"TD-4650TNWBR\r\n".to_vec());
    backend.attach(r_dev);

    // 2. Candidate without MDL on official TD-4420TN PID (0x20C1) resolves via `~!T`.
    let mut cand_dev = mock_brother_usb(0x20C1, "FBPL-C1", None, None);
    let cand_key = cand_dev.summary.device_key.clone();
    cand_dev.push_bulk_read(normal.clone());
    cand_dev.push_bulk_read(b"TD-4420TN\r\n".to_vec());
    backend.attach(cand_dev);

    // 3. Faulted FBPL device (head open): probe does NOT send `~!T\r\n`.
    let mut err_dev = mock_brother_usb(0x20C1, "FBPL-E1", Some("TD-4420TN"), Some("TD-4420TN"));
    let err_key = err_dev.summary.device_key.clone();
    let head_open = fbpl_frame(0x45, 0x40, 0x40, 0x60);
    err_dev.push_bulk_read(head_open.clone());
    backend.attach(err_dev);

    let mgr = make_manager(backend.clone());
    let devs = mgr.list_devices().await.unwrap();
    let d_r = devs.iter().find(|d| d.summary.device_key == r_key).unwrap();
    assert_eq!(d_r.adapter, "brother_fbpl");
    assert_eq!(d_r.catalog_model.as_ref().unwrap().model, "TD-4650TNWBR");
    assert_eq!(d_r.confidence, IdentificationConfidence::Confirmed);

    let p_r = mgr
        .probe(&DeviceProbeRequest {
            device_key: r_key.clone(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(p_r.ok, "{p_r:?}");
    assert_eq!(p_r.status_format, Some(RawStatusFormat::BrotherFbpl8b));
    assert_eq!(p_r.model_hint.as_deref(), Some("TD-4650TNWBR"));
    assert_eq!(
        p_r.raw_status_b64.as_deref(),
        Some(encode_b64(&normal).as_str())
    );
    let r_snap = snapshot(&backend, &r_key);
    assert!(!r_snap.opened);
    assert_eq!(r_snap.written_chunks[0], vec![0x1B, 0x21, 0x53]);
    assert_eq!(r_snap.written_chunks[1], b"~!T\r\n".to_vec());
    // Must NEVER send 32B `ESC i S` to an FBPL device.
    assert!(
        !r_snap
            .written_chunks
            .iter()
            .any(|c| c.as_slice() == [0x1B, 0x69, 0x53])
    );

    let p_cand = mgr
        .probe(&DeviceProbeRequest {
            device_key: cand_key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_fbpl".into()),
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(p_cand.ok, "{p_cand:?}");
    assert_eq!(p_cand.model_hint.as_deref(), Some("TD-4420TN"));
    assert!(!snapshot(&backend, &cand_key).opened);

    let p_err = mgr
        .probe(&DeviceProbeRequest {
            device_key: err_key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_fbpl".into()),
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(p_err.ok, "{p_err:?}");
    assert_eq!(
        p_err.raw_status_b64.as_deref(),
        Some(encode_b64(&head_open).as_str())
    );
    let err_snap = snapshot(&backend, &err_key);
    assert!(!err_snap.opened);
    assert_eq!(err_snap.written_chunks, vec![vec![0x1B, 0x21, 0x53]]);
}

#[tokio::test(start_paused = true)]
async fn fbpl_full_job_allows_low_warning_rejects_concurrent_probe_and_releases_handle() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x20C1, "FBPL-J1", Some("TD-4420TN"), Some("TD-4420TN"));
    let key = dev.summary.device_key.clone();

    // Non-blocking warning (`paper_low` = 0x41 in byte 2) must still allow printing.
    let ready_low = fbpl_frame(0x40, 0x41, 0x40, 0x40);
    let imaging = fbpl_frame(0x57, 0x41, 0x40, 0x40);
    let printing = fbpl_frame(0x50, 0x41, 0x40, 0x40);
    let waiting_take = fbpl_frame(0x4C, 0x41, 0x40, 0x40);
    let normal_done = fbpl_frame(0x40, 0x41, 0x40, 0x40);

    dev.push_bulk_read(ready_low);
    dev.bulk_reads.push_back(BulkReadStep::Bytes {
        data: imaging,
        delay: Duration::from_millis(45),
    });
    dev.push_bulk_read(printing);
    dev.push_bulk_read(waiting_take);
    dev.push_bulk_read(normal_done.clone());
    // Follow-up probe after completion.
    dev.push_bulk_read(normal_done.clone());
    dev.push_bulk_read(b"TD-4420TN\r\n".to_vec());
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let payload = b"SIZE 50 mm,30 mm\r\nGAP 3 mm,0 mm\r\nCLS\r\nPRINT 1,3\r\n".to_vec();
    let dispatch = fbpl_dispatch("job-fbpl-1", &key, "TD-4420TN", &payload, 3, 400);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let mgr_probe = mgr.clone();
    let key_probe = key.clone();
    let probe_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        mgr_probe
            .probe(&DeviceProbeRequest {
                device_key: key_probe,
                transport: TransportKind::Usb,
                adapter: Some("brother_fbpl".into()),
                model: None,
                timeout_ms: Some(250),
                no_connect: false,
            })
            .await
    });

    let res = mgr.execute_job(&dispatch, &payload, Some(tx)).await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 3);
    assert_eq!(res.transmitted_pages, Some(3));
    assert_eq!(res.final_raw_status_b64, Some(encode_b64(&normal_done)));

    assert_eq!(
        probe_task.await.unwrap().error_code,
        Some(ErrorCode::DeviceBusyPrinting)
    );

    let mut phases = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        phases.push(ev.phase);
    }
    assert!(phases.contains(&JobPhase::PreCheckPassed));
    assert!(phases.contains(&JobPhase::WritingStarted));
    assert!(phases.contains(&JobPhase::WaitingHardware));
    assert!(phases.contains(&JobPhase::PageConfirmed));

    // Replay blocked and idle handle released.
    let replay = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(replay.outcome, JobOutcome::PreStartFailed);
    assert_eq!(replay.error_code, Some(ErrorCode::InvalidRequest));
    assert!(!snapshot(&backend, &key).opened);

    let after = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_fbpl".into()),
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(after.ok, "{after:?}");
    assert!(!snapshot(&backend, &key).opened);
}

#[tokio::test]
async fn fbpl_pre_start_failures_and_mid_print_interrupt_fault_and_timeout() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x20C1, "FBPL-F1", None, None);
    let key = dev.summary.device_key.clone();

    let normal = fbpl_frame(0x40, 0x40, 0x40, 0x40);
    let busy_printing = fbpl_frame(0x50, 0x40, 0x40, 0x40);
    let paper_empty = fbpl_frame(0x45, 0x40, 0x40, 0x41);
    let paused = fbpl_frame(0x60, 0x40, 0x40, 0x40);

    // 1. Pre-start busy (`PrintingBatch`).
    dev.push_bulk_read(busy_printing);
    // 2. Pre-start fatal error (`paper_empty`).
    dev.push_bulk_read(paper_empty);
    // 3. Pre-start `~!T` model mismatch (Candidate reports `TJ-4005DN`, expected `TD-4420TN`).
    dev.push_bulk_read(normal.clone());
    dev.push_bulk_read(b"TJ-4005DN\r\n".to_vec());
    // 4. Mid-print fault during poll (`Pause` after `Imaging`).
    dev.push_bulk_read(normal.clone());
    dev.push_bulk_read(b"TD-4420TN\r\n".to_vec());
    dev.push_bulk_read(fbpl_frame(0x57, 0x40, 0x40, 0x40));
    dev.push_bulk_read(paused);
    // 5. Mid-print timeout without observing activity (permanent Normal replies).
    dev.push_bulk_read(normal.clone());
    dev.push_bulk_read(b"TD-4420TN\r\n".to_vec());
    for _ in 0..40 {
        dev.push_bulk_read(normal.clone());
    }
    // 6. Mid-print write detach.
    dev.push_bulk_read(normal.clone());
    dev.push_bulk_read(b"TD-4420TN\r\n".to_vec());
    backend.attach(dev);

    let mgr = make_manager(backend.clone());
    let payload = b"CLS\r\nPRINT 1,2\r\n".to_vec();

    // 0. Invalid expected_media variant rejected before opening USB.
    let mut bad_media = fbpl_dispatch("job-fbpl-badm", &key, "TD-4420TN", &payload, 2, 200);
    bad_media.expected_media = Some(ExpectedMedia::BrotherTdRj(ExpectedBrotherTdRjMedia {
        series_code: 0x35,
        model_code: 0x42,
    }));
    let r0 = mgr.execute_job(&bad_media, &payload, None).await;
    assert_eq!(r0.outcome, JobOutcome::PreStartFailed);
    assert_eq!(r0.error_code, Some(ErrorCode::InvalidRequest));

    // 1. Pre-start busy -> recoverable.
    let r1 = mgr
        .execute_job(
            &fbpl_dispatch("job-fbpl-f1", &key, "TD-4420TN", &payload, 2, 200),
            &payload,
            None,
        )
        .await;
    assert_eq!(r1.outcome, JobOutcome::PreStartFailed);
    assert!(r1.busy);
    assert_eq!(r1.error_code, Some(ErrorCode::DeviceBusyExternal));
    assert!(!mgr.journal().has_started("job-fbpl-f1"));

    // 2. Pre-start paper empty -> non-busy PreStartFailed.
    let r2 = mgr
        .execute_job(
            &fbpl_dispatch("job-fbpl-f2", &key, "TD-4420TN", &payload, 2, 200),
            &payload,
            None,
        )
        .await;
    assert_eq!(r2.outcome, JobOutcome::PreStartFailed);
    assert!(!r2.busy);
    assert_eq!(r2.error_code, Some(ErrorCode::DeviceErrorState));

    // 3. Pre-start `~!T` model mismatch -> PreStartFailed ModelMismatch, 0 print bytes written.
    let r3 = mgr
        .execute_job(
            &fbpl_dispatch("job-fbpl-f3", &key, "TD-4420TN", &payload, 2, 200),
            &payload,
            None,
        )
        .await;
    assert_eq!(r3.outcome, JobOutcome::PreStartFailed);
    assert_eq!(r3.error_code, Some(ErrorCode::ModelMismatch));
    assert!(!mgr.journal().has_started("job-fbpl-f3"));

    // 4. Mid-print pause during poll -> Uncertain (confirmed=0, transmitted=2).
    let r4 = mgr
        .execute_job(
            &fbpl_dispatch("job-fbpl-f4", &key, "TD-4420TN", &payload, 2, 200),
            &payload,
            None,
        )
        .await;
    assert_eq!(r4.outcome, JobOutcome::Uncertain);
    assert_eq!(r4.confirmed_pages, 0);
    assert_eq!(r4.transmitted_pages, Some(2));
    assert_eq!(r4.error_code, Some(ErrorCode::DeviceErrorState));

    // 5. Permanent Normal without activity -> Uncertain DeviceTimeout.
    let r5 = mgr
        .execute_job(
            &fbpl_dispatch("job-fbpl-f5", &key, "TD-4420TN", &payload, 2, 100),
            &payload,
            None,
        )
        .await;
    assert_eq!(r5.outcome, JobOutcome::Uncertain);
    assert_eq!(r5.confirmed_pages, 0);
    assert_eq!(r5.transmitted_pages, Some(2));
    assert_eq!(r5.error_code, Some(ErrorCode::DeviceTimeout));

    // 6. Write detach during payload write -> Uncertain DeviceDetached.
    backend.with_device(&key, |d| {
        d.bulk_reads.clear();
        d.push_bulk_read(normal.clone());
        d.push_bulk_read(b"TD-4420TN\r\n".to_vec());
        d.bulk_writes.push_back(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        }); // <ESC>!S
        d.bulk_writes.push_back(BulkWriteRule::Accept {
            delay: Duration::ZERO,
        }); // ~!T
        d.bulk_writes.push_back(BulkWriteRule::Detached); // payload write
    });
    let r6 = mgr
        .execute_job(
            &fbpl_dispatch("job-fbpl-f6", &key, "TD-4420TN", &payload, 2, 200),
            &payload,
            None,
        )
        .await;
    assert_eq!(r6.outcome, JobOutcome::Uncertain);
    assert_eq!(r6.confirmed_pages, 0);
    assert_eq!(r6.transmitted_pages, Some(2));
    assert_eq!(r6.error_code, Some(ErrorCode::DeviceDetached));
    assert!(!snapshot(&backend, &key).opened);
}
