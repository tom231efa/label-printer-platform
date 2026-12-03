//! Parity tests for Brother PT dual-bay PVC tube execution across USB and generic `ByteChannel`
//! (shared by USB, Bluetooth Classic, BLE, and Wi-Fi Direct TCP two-way fallback).

use super::{
    DeviceManager, DeviceSlot, SessionConfig,
    brother::{BrotherJobParams, execute_brother_job_on_channel},
};
use crate::{
    catalog::CatalogStore,
    channel::{ByteChannel, ChannelError, ChannelResult},
    identify::UsbDeviceSummary,
    state::WriteJournal,
    usb::mock::{MockUsbBackend, MockUsbDevice},
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherUsbPlan, ByteRange, ErrorCode, ExpectedBrotherMedia, ExpectedMedia,
    JobDispatch, JobOutcome, TransportKind, TransportPlan, USB_CLASS_PRINTER, VENDOR_BROTHER,
    build_usb_device_key,
};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, future::Future, pin::Pin, sync::Arc, time::Duration};

pub(super) fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn make_usb_manager(backend: Arc<MockUsbBackend>) -> DeviceManager {
    DeviceManager::new(
        backend,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
}

fn mock_brother_usb_device(model: &str, pid: u16, serial: &str) -> MockUsbDevice {
    let (device_key, _) = build_usb_device_key(VENDOR_BROTHER, pid, Some(serial), Some("1-2"));
    MockUsbDevice::new(UsbDeviceSummary {
        device_key,
        vid: VENDOR_BROTHER,
        pid,
        interface_class: USB_CLASS_PRINTER,
        interface_number: 0,
        serial: Some(serial.to_owned()),
        port_path: Some("1-2".into()),
        container_id: None,
        location_warning: None,
        manufacturer_string: Some("Brother".into()),
        product_string: Some(model.to_owned()),
        ieee1284_id: Some(format!("MFG:Brother;CMD:PT-CBP;MDL:{model};CLS:PRINTER;")),
        hardware_id: None,
        mount_path: None,
    })
}

/// Builds a 32-byte Brother PT status frame including bytes 26..=29 for dual-bay PVC tube printers.
#[allow(clippy::too_many_arguments)]
pub(super) fn dual_bay_status(
    model_code: u8,
    width_code: u8,
    media_type: u8,
    state_type: u8,
    phase_type: u8,
    tube_code: u8,
    ribbon_code: u8,
    ribbon_level: u8,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, model_code, 0x30]);
    f[6] = 0x04;
    f[10] = width_code;
    f[11] = media_type;
    f[18] = state_type;
    f[19] = phase_type;
    f[24] = if media_type == 0x01 { 0x01 } else { 0x70 };
    f[25] = 0x08;
    f[26] = 0x08;
    f[27] = tube_code;
    f[28] = ribbon_code;
    f[29] = ribbon_level;
    f
}

/// Minimal wire-accurate Brother PT PVC tube page (`200*0 + ESC @ + ESC i a 01 + ESC i z 86 12 ...`).
pub(super) fn pvc_tube_page(first_page: bool, width_n3: u8, end_byte: u8) -> Vec<u8> {
    let mut page = Vec::new();
    if first_page {
        page.resize(200, 0x00);
        page.extend_from_slice(&[0x1B, 0x40, 0x1B, 0x69, 0x61, 0x01]);
    }
    page.extend_from_slice(&[
        0x1B, 0x69, 0x7A, 0x86, 0x12, width_n3, 0x00, 86, 0, 0, 0, 2, 0,
    ]);
    page.extend_from_slice(&[0x1B, 0x69, 0x4D, 0x00, 0x1B, 0x69, 0x4B, 0x08]);
    page.extend_from_slice(&[0x1B, 0x69, 0x64, 28, 0, 0x4D, 0x00, end_byte]);
    page
}

/// Minimal wire-accurate Brother PT normal laminated tape page (`ESC i z 84 00 ...`).
pub(super) fn normal_tape_page(width_mm: u8) -> Vec<u8> {
    let mut page = vec![0x00; 200];
    page.extend_from_slice(&[0x1B, 0x40, 0x1B, 0x69, 0x61, 0x01]);
    page.extend_from_slice(&[
        0x1B, 0x69, 0x7A, 0x84, 0x00, width_mm, 0x00, 86, 0, 0, 0, 2, 0,
    ]);
    page.extend_from_slice(&[0x1B, 0x69, 0x4D, 0x40, 0x1B, 0x69, 0x41, 0x01]);
    page.extend_from_slice(&[
        0x1B, 0x69, 0x4B, 0x08, 0x1B, 0x69, 0x64, 14, 0, 0x4D, 0x00, 0x1A,
    ]);
    page
}

fn usb_pt_dispatch(
    job_id: &str,
    device_key: &str,
    model: &str,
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
        model: model.into(),
        payload_url: format!("/api/agent/jobs/{job_id}/payload"),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages,
        expected_media: expected.map(ExpectedMedia::Brother),
        transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages,
            chunk_size: 256,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 400,
            print_timeout_ms: 1_000,
        }),
    }
}

struct MemoryByteChannel {
    reads: VecDeque<Vec<u8>>,
    written: Vec<u8>,
}

impl MemoryByteChannel {
    fn new(reads: Vec<Vec<u8>>) -> Self {
        Self {
            reads: reads.into(),
            written: Vec::new(),
        }
    }
}

impl ByteChannel for MemoryByteChannel {
    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        _timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = ChannelResult<usize>> + Send + 'a>> {
        self.written.extend_from_slice(data);
        Box::pin(std::future::ready(Ok(data.len())))
    }

    fn read<'a>(
        &'a mut self,
        _max_len: usize,
        _timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = ChannelResult<Vec<u8>>> + Send + 'a>> {
        // Hold replies until the host sends at least `ESC i S` so stale-FIFO draining does not
        // consume scripted replies.
        let next = if self.written.is_empty() {
            Err(ChannelError::Timeout)
        } else {
            self.reads.pop_front().ok_or(ChannelError::Timeout)
        };
        Box::pin(std::future::ready(next))
    }

    fn close<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = ChannelResult<()>> + Send + 'a>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

#[tokio::test]
async fn usb_dual_bay_pvc_tube_completes_with_empty_tape_slot_and_rejects_invalid_cases() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut e850 = mock_brother_usb_device("PT-E850TKW", 0x2083, "SIM-PVC-850");
    let e850_key = e850.summary.device_key.clone();

    let idle = dual_bay_status(0x6D, 0, 0x00, 0x00, 0x00, 1, 1, 0);
    let p_print = dual_bay_status(0x6D, 0, 0x00, 0x06, 0x01, 1, 1, 0);
    let p_done = dual_bay_status(0x6D, 0, 0x00, 0x01, 0x01, 1, 1, 0);
    let p_wait = dual_bay_status(0x6D, 0, 0x00, 0x06, 0x00, 1, 1, 0);
    e850.push_bulk_read(idle.clone());
    for _ in 0..2 {
        e850.push_bulk_read(p_print.clone());
        e850.push_bulk_read(p_done.clone());
        e850.push_bulk_read(p_wait.clone());
    }
    backend.attach(e850);
    let mgr = make_usb_manager(backend.clone());

    let p1 = pvc_tube_page(true, 7, 0x0C);
    let p2 = pvc_tube_page(false, 7, 0x1A);
    let payload = [p1.as_slice(), p2.as_slice()].concat();
    let ranges = vec![
        ByteRange {
            offset: 0,
            len: p1.len(),
        },
        ByteRange {
            offset: p1.len(),
            len: p2.len(),
        },
    ];
    let expected_empty = ExpectedBrotherMedia {
        model_code: 0x6D,
        media_type: 0x00,
        media_width_code: 0,
        media_length_mm: 0,
        tape_color: 0x70,
        text_color: 0x08,
    };
    let dispatch = usb_pt_dispatch(
        "job-pvc-usb-ok",
        &e850_key,
        "PT-E850TKW",
        &payload,
        ranges.clone(),
        Some(expected_empty.clone()),
    );
    let res = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 2);

    // Normal tape job on dual-bay printer with empty tape bay and ready tube bay is still rejected.
    backend.with_device(&e850_key, |d| {
        d.written_chunks.clear();
        d.push_bulk_read(idle.clone());
    });
    let normal = normal_tape_page(24);
    let normal_dispatch = usb_pt_dispatch(
        "job-normal-empty-rejected",
        &e850_key,
        "PT-E850TKW",
        &normal,
        vec![ByteRange {
            offset: 0,
            len: normal.len(),
        }],
        None,
    );
    let normal_res = mgr.execute_job(&normal_dispatch, &normal, None).await;
    assert_eq!(normal_res.outcome, JobOutcome::PreStartFailed);
    assert_eq!(normal_res.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(normal_res.message.as_deref(), Some("未装标签带"));
    assert_eq!(backend.written_bytes(&e850_key), vec![0x1B, 0x69, 0x53]);

    // Tube bay faults on empty tape bay reject pre-start cleanly with matching messages.
    for (suffix, tube, ribbon, level, expected_msg) in [
        ("no-tube", 0u8, 1u8, 0u8, "未装标签带"),
        ("no-ribbon", 1, 0, 0, "未装套管碳带"),
        ("depleted-3", 1, 1, 3, "套管碳带已用完"),
        ("depleted-4", 1, 1, 4, "套管碳带已用完"),
    ] {
        backend.with_device(&e850_key, |d| {
            d.written_chunks.clear();
            d.push_bulk_read(dual_bay_status(
                0x6D, 0, 0x00, 0x00, 0x00, tube, ribbon, level,
            ));
        });
        let bad_disp = usb_pt_dispatch(
            &format!("job-pvc-{suffix}"),
            &e850_key,
            "PT-E850TKW",
            &payload,
            ranges.clone(),
            Some(expected_empty.clone()),
        );
        let bad_res = mgr.execute_job(&bad_disp, &payload, None).await;
        assert_eq!(
            bad_res.outcome,
            JobOutcome::PreStartFailed,
            "case={suffix}: {bad_res:?}"
        );
        assert_eq!(bad_res.error_code, Some(ErrorCode::DeviceErrorState));
        assert_eq!(
            bad_res.message.as_deref(),
            Some(expected_msg),
            "case={suffix}"
        );
        assert_eq!(backend.written_bytes(&e850_key), vec![0x1B, 0x69, 0x53]);
    }

    // TZe loaded in tape bay (width=24, media=0x01) + tube bay ready -> PVC tube succeeds;
    // tube missing with TZe loaded rejects with "未装 PVC 套管".
    backend.with_device(&e850_key, |d| {
        d.written_chunks.clear();
        d.push_bulk_read(dual_bay_status(0x6D, 24, 0x01, 0x00, 0x00, 1, 1, 0));
        d.push_bulk_read(dual_bay_status(0x6D, 24, 0x01, 0x06, 0x01, 1, 1, 0));
        d.push_bulk_read(dual_bay_status(0x6D, 24, 0x01, 0x01, 0x01, 1, 1, 0));
        d.push_bulk_read(dual_bay_status(0x6D, 24, 0x01, 0x06, 0x00, 1, 1, 0));
    });
    let one_pvc = pvc_tube_page(true, 7, 0x1A);
    let expected_tze = ExpectedBrotherMedia {
        model_code: 0x6D,
        media_type: 0x01,
        media_width_code: 24,
        media_length_mm: 0,
        tape_color: 0x01,
        text_color: 0x08,
    };
    let tze_pvc_disp = usb_pt_dispatch(
        "job-pvc-with-tze",
        &e850_key,
        "PT-E850TKW",
        &one_pvc,
        vec![ByteRange {
            offset: 0,
            len: one_pvc.len(),
        }],
        Some(expected_tze.clone()),
    );
    let tze_pvc_res = mgr.execute_job(&tze_pvc_disp, &one_pvc, None).await;
    assert_eq!(
        tze_pvc_res.outcome,
        JobOutcome::Completed,
        "{tze_pvc_res:?}"
    );

    backend.with_device(&e850_key, |d| {
        d.written_chunks.clear();
        d.push_bulk_read(dual_bay_status(0x6D, 24, 0x01, 0x00, 0x00, 0, 0, 0));
    });
    let tze_no_tube = usb_pt_dispatch(
        "job-pvc-tze-no-tube",
        &e850_key,
        "PT-E850TKW",
        &one_pvc,
        vec![ByteRange {
            offset: 0,
            len: one_pvc.len(),
        }],
        Some(expected_tze),
    );
    let tze_no_tube_res = mgr.execute_job(&tze_no_tube, &one_pvc, None).await;
    assert_eq!(tze_no_tube_res.outcome, JobOutcome::PreStartFailed);
    assert_eq!(tze_no_tube_res.message.as_deref(), Some("未装 PVC 套管"));

    // PT-E800T (0x6B) and PT-E800TK (0x6C) also pass with empty tape slot and ready tube bay.
    for (model, pid, code, serial) in [
        ("PT-E800T", 0x2081u16, 0x6Bu8, "SIM-E800T"),
        ("PT-E800TK", 0x2082, 0x6C, "SIM-E800TK"),
    ] {
        let mut dev = mock_brother_usb_device(model, pid, serial);
        let key = dev.summary.device_key.clone();
        dev.push_bulk_read(dual_bay_status(code, 0, 0x00, 0x00, 0x00, 1, 1, 0));
        dev.push_bulk_read(dual_bay_status(code, 0, 0x00, 0x06, 0x01, 1, 1, 0));
        dev.push_bulk_read(dual_bay_status(code, 0, 0x00, 0x01, 0x01, 1, 1, 0));
        dev.push_bulk_read(dual_bay_status(code, 0, 0x00, 0x06, 0x00, 1, 1, 0));
        backend.attach(dev);
        let disp = usb_pt_dispatch(
            &format!("job-pvc-{model}"),
            &key,
            model,
            &one_pvc,
            vec![ByteRange {
                offset: 0,
                len: one_pvc.len(),
            }],
            Some(ExpectedBrotherMedia {
                model_code: code,
                media_type: 0x00,
                media_width_code: 0,
                media_length_mm: 0,
                tape_color: 0x70,
                text_color: 0x08,
            }),
        );
        let r = mgr.execute_job(&disp, &one_pvc, None).await;
        assert_eq!(r.outcome, JobOutcome::Completed, "model={model}: {r:?}");
    }

    // Non-dual-bay PT-P950NW (0x70) with media_type=0x00 is still rejected.
    let mut p950 = MockUsbDevice::brother_pt_p950nw("SIM-P950-PVC");
    let p950_key = p950.summary.device_key.clone();
    p950.push_bulk_read(dual_bay_status(0x70, 0, 0x00, 0x00, 0x00, 1, 1, 0));
    backend.attach(p950);
    let p950_disp = usb_pt_dispatch(
        "job-pvc-p950-rejected",
        &p950_key,
        "PT-P950NW",
        &one_pvc,
        vec![ByteRange {
            offset: 0,
            len: one_pvc.len(),
        }],
        None,
    );
    let p950_res = mgr.execute_job(&p950_disp, &one_pvc, None).await;
    assert_eq!(p950_res.outcome, JobOutcome::PreStartFailed);
    assert_eq!(p950_res.message.as_deref(), Some("未装标签带"));
}

#[tokio::test]
async fn byte_channel_dual_bay_pvc_checks_completion_against_starting_width_byte() {
    let backend = Arc::new(MockUsbBackend::new());
    let mgr = make_usb_manager(backend);
    let catalog = mgr.catalog().current();
    let slot = DeviceSlot::default();
    let page = pvc_tube_page(true, 7, 0x1A);
    let range = [ByteRange {
        offset: 0,
        len: page.len(),
    }];
    let params = BrotherJobParams {
        pages: &range,
        chunk_size: 256,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        status_timeout_ms: 400,
        print_timeout_ms: 1_000,
        post_connect_delay: Duration::ZERO,
        pre_close_delay: Duration::ZERO,
        trailing_waiting_grace: None,
    };

    // 1. Over a generic ByteChannel (USB/BT/BLE/TCP), empty tape slot (width=0) completes when
    // completion frames keep starting byte 10 width=0.
    let mut ch_ok = MemoryByteChannel::new(vec![
        dual_bay_status(0x6D, 0, 0x00, 0x00, 0x00, 1, 1, 0),
        dual_bay_status(0x6D, 0, 0x00, 0x06, 0x01, 1, 1, 0),
        dual_bay_status(0x6D, 0, 0x00, 0x01, 0x01, 1, 1, 0),
        dual_bay_status(0x6D, 0, 0x00, 0x06, 0x00, 1, 1, 0),
    ]);
    let disp_ok = usb_pt_dispatch(
        "job-ch-pvc-ok",
        "bt:e850",
        "PT-E850TKW",
        &page,
        range.to_vec(),
        None,
    );
    let ok = execute_brother_job_on_channel(
        &mgr, &mut ch_ok, &slot, &catalog, &disp_ok, params, &page, None,
    )
    .await;
    assert_eq!(ok.outcome, JobOutcome::Completed, "{ok:?}");

    // 2. If byte 10 width changes between pre-start (0) and completion (24), fail as Uncertain.
    let mut ch_width_changed = MemoryByteChannel::new(vec![
        dual_bay_status(0x6D, 0, 0x00, 0x00, 0x00, 1, 1, 0),
        dual_bay_status(0x6D, 0, 0x00, 0x06, 0x01, 1, 1, 0),
        dual_bay_status(0x6D, 24, 0x01, 0x01, 0x01, 1, 1, 0),
    ]);
    let disp_wc = usb_pt_dispatch(
        "job-ch-pvc-wc",
        "bt:e850",
        "PT-E850TKW",
        &page,
        range.to_vec(),
        None,
    );
    let wc = execute_brother_job_on_channel(
        &mgr,
        &mut ch_width_changed,
        &slot,
        &catalog,
        &disp_wc,
        params,
        &page,
        None,
    )
    .await;
    assert_eq!(wc.outcome, JobOutcome::Uncertain, "{wc:?}");
    assert_eq!(wc.error_code, Some(ErrorCode::MediaChanged));

    // 3. If tube ribbon runs out on completion frame (level=3), fail as Uncertain.
    let mut ch_depleted = MemoryByteChannel::new(vec![
        dual_bay_status(0x6D, 0, 0x00, 0x00, 0x00, 1, 1, 0),
        dual_bay_status(0x6D, 0, 0x00, 0x06, 0x01, 1, 1, 0),
        dual_bay_status(0x6D, 0, 0x00, 0x01, 0x01, 1, 1, 0),
        dual_bay_status(0x6D, 0, 0x00, 0x06, 0x00, 1, 1, 3),
    ]);
    let disp_dep = usb_pt_dispatch(
        "job-ch-pvc-dep",
        "bt:e850",
        "PT-E850TKW",
        &page,
        range.to_vec(),
        None,
    );
    let dep = execute_brother_job_on_channel(
        &mgr,
        &mut ch_depleted,
        &slot,
        &catalog,
        &disp_dep,
        params,
        &page,
        None,
    )
    .await;
    assert_eq!(dep.outcome, JobOutcome::Uncertain, "{dep:?}");
    assert_eq!(dep.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(dep.message.as_deref(), Some("套管碳带已用完"));
}
