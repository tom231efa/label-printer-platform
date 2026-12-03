//! Mock USB session tests covering Brother VC-500W (`brother_vc500w` / `vc-zink`):
//! PID `0x20B0` discovery, `<config.xml>\0<status.xml>` probe, multi-copy print with
//! stale-`SUCCESS` guard & 1st-ACK Busy retry, cassette mismatch `PreStartFailed`, and
//! mid-print error `Uncertain` without auto-resend.

use super::*;
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::{
    BrotherVc500wDispatchPlan, BrotherVc500wUsbPlan, ExpectedBrotherVc500wMedia,
    VC500W_REQUEST_CONFIG_XML, VC500W_REQUEST_STATUS_XML,
};

fn framed_xml(body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><status><code>0</code><datasize>{}</datasize></status>",
        body.len()
    )
    .into_bytes();
    out.push(0x00);
    out.extend_from_slice(body);
    out
}

fn ack_xml(code: i32) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><status><code>{code}</code></status>")
        .into_bytes()
}

fn sample_config_xml(cassette: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><config><model_name>Brother VC-500W</model_name><serial_number>VC001234</serial_number><crossweb_dpi>313</crossweb_dpi><cassette_type>{cassette}</cassette_type><mediaModes><mediaMode><mode>vivid</mode><speed>1</speed><lpi>313</lpi></mediaMode></mediaModes></config>"#
    )
    .into_bytes()
}

fn sample_status_xml(state: &str, stage: &str, err: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><status><print_state>{state}</print_state><print_job_stage>{stage}</print_job_stage><print_job_error>{err}</print_job_error><remain>120.0</remain></status>"#
    )
    .into_bytes()
}

fn build_vc500w_job(
    job_id: &str,
    device_key: &str,
    copies: usize,
    cassette: &str,
) -> (JobDispatch, Vec<u8>) {
    let rgb = vec![0x7F_u8; 48];
    let mut blob = rgb.clone();
    let rgb_range = ByteRange {
        offset: 0,
        len: rgb.len(),
    };
    let mut dispatches = Vec::with_capacity(copies);
    for idx in 0..copies {
        let cut = if idx + 1 < copies { "half" } else { "full" };
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<print>\n<mode>vivid</mode>\n<datasize>{}</datasize>\n<cutmode>{cut}</cutmode>\n</print>",
            rgb.len()
        );
        let offset = blob.len();
        let bytes = xml.as_bytes();
        blob.extend_from_slice(bytes);
        dispatches.push(BrotherVc500wDispatchPlan {
            xml_command: ByteRange {
                offset,
                len: bytes.len(),
            },
            raw_rgb: rgb_range,
        });
    }
    let dispatch = JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        adapter: "brother_vc500w".into(),
        model: "VC-500W".into(),
        payload_url: "/api/agent/jobs/vc/payload".into(),
        payload_ticket: "ticket-vc".into(),
        payload_sha256: sha256_hex(&blob),
        payload_bytes: blob.len(),
        total_pages: copies,
        expected_media: Some(ExpectedMedia::BrotherVc500w(ExpectedBrotherVc500wMedia {
            cassette_type: cassette.into(),
        })),
        transport_plan: TransportPlan::BrotherVc500wUsb(BrotherVc500wUsbPlan {
            dispatches,
            chunk_size: 16,
            read_ack_timeout_ms: 1_000,
            data_ack_timeout_ms: 1_000,
            write_timeout_ms: 1_000,
            completion_timeout_ms: 2_000,
            busy_send_retries: 2,
        }),
    };
    (dispatch, blob)
}

#[tokio::test]
async fn vc500w_usb_probe_multicopy_stale_success_guard_busy_retry_and_failures() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = mock_brother_usb(0x20B0, "VC001234", Some("Brother VC-500W"), Some("VC-500W"));
    let cfg_2 = sample_config_xml("2");
    let st_ready = sample_status_xml("IDLE", "READY FOR PRINT", "NONE");
    let st_stale_success = sample_status_xml("IDLE", "SUCCESS", "NONE");
    let st_printing = sample_status_xml("BUSY", "PRINTING", "NONE");

    // 1. Probe sequence: config.xml + status.xml.
    dev.push_bulk_read(framed_xml(&cfg_2));
    dev.push_bulk_read(framed_xml(&st_ready));

    // 2. Successful 2-copy print:
    // Pre-check config + status (SUCCESS from previous job).
    dev.push_bulk_read(framed_xml(&cfg_2));
    dev.push_bulk_read(framed_xml(&st_stale_success));
    // Copy 1: 1st ACK Busy -> retry -> Ready -> RGB -> 2nd ACK Ready -> stale SUCCESS ignored -> PRINTING -> SUCCESS.
    dev.push_bulk_read(ack_xml(1));
    dev.push_bulk_read(ack_xml(0));
    dev.push_bulk_read(ack_xml(0));
    dev.push_bulk_read(framed_xml(&st_stale_success));
    dev.push_bulk_read(framed_xml(&st_printing));
    dev.push_bulk_read(framed_xml(&st_stale_success));
    // Copy 2: 1st ACK Ready -> RGB -> 2nd ACK Ready -> PREPARING PRINT -> READY_FOR_CUT.
    dev.push_bulk_read(ack_xml(0));
    dev.push_bulk_read(ack_xml(0));
    dev.push_bulk_read(framed_xml(&sample_status_xml(
        "BUSY",
        "PREPARING PRINT",
        "NONE",
    )));
    dev.push_bulk_read(framed_xml(&sample_status_xml(
        "IDLE",
        "READY_FOR_CUT",
        "NONE",
    )));

    let key = dev.summary.device_key.clone();
    backend.attach(dev);
    let mgr = make_manager(backend.clone());

    let listed = mgr.list_devices().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].adapter, "brother_vc500w");
    assert_eq!(listed[0].confidence, IdentificationConfidence::Confirmed);

    // Probe check.
    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::Usb,
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
            timeout_ms: Some(1_000),
            no_connect: false,
        })
        .await;
    assert!(probe.ok, "{probe:?}");
    assert_eq!(probe.status_format, Some(RawStatusFormat::BrotherVc500wXml));
    assert_eq!(probe.model_hint.as_deref(), Some("VC-500W"));
    let raw = BASE64
        .decode(probe.raw_status_b64.as_deref().unwrap())
        .unwrap();
    let sep = raw.iter().position(|&b| b == 0x00).unwrap();
    assert_eq!(&raw[..sep], cfg_2.as_slice());
    assert_eq!(&raw[sep + 1..], st_ready.as_slice());
    let writes: Vec<u8> = snapshot(&backend, &key)
        .written_chunks
        .into_iter()
        .flatten()
        .collect();
    assert!(
        writes
            .windows(VC500W_REQUEST_CONFIG_XML.len())
            .any(|w| w == VC500W_REQUEST_CONFIG_XML)
    );
    assert!(
        writes
            .windows(VC500W_REQUEST_STATUS_XML.len())
            .any(|w| w == VC500W_REQUEST_STATUS_XML)
    );

    // Multi-copy print with progress verification.
    let (dispatch, blob) = build_vc500w_job("vc-ok-2", &key, 2, "2");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let res = mgr.execute_job(&dispatch, &blob, Some(tx)).await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{res:?}");
    assert_eq!(res.confirmed_pages, 2);
    assert_eq!(res.transmitted_pages, Some(2));
    let mut phases = Vec::new();
    while let Ok(p) = rx.try_recv() {
        phases.push((p.phase, p.confirmed_pages));
    }
    assert!(phases.contains(&(JobPhase::PreCheckPassed, 0)));
    assert!(phases.contains(&(JobPhase::WritingStarted, 0)));
    assert!(phases.contains(&(JobPhase::PageConfirmed, 1)));
    assert!(phases.contains(&(JobPhase::PageConfirmed, 2)));

    // 3. Cassette mismatch before byte 0 -> PreStartFailed with MediaChanged.
    backend.with_device(&key, |d| {
        d.push_bulk_read(framed_xml(&sample_config_xml("1")));
        d.push_bulk_read(framed_xml(&st_ready));
    });
    let (mismatch_dispatch, mismatch_blob) = build_vc500w_job("vc-mismatch", &key, 1, "2");
    let mismatch_res = mgr
        .execute_job(&mismatch_dispatch, &mismatch_blob, None)
        .await;
    assert_eq!(mismatch_res.outcome, JobOutcome::PreStartFailed);
    assert_eq!(mismatch_res.error_code, Some(ErrorCode::MediaChanged));
    assert_eq!(mismatch_res.confirmed_pages, 0);

    // 4. Mid-print DOOR OPEN error after 2nd ACK -> Uncertain (never auto-resend).
    backend.with_device(&key, |d| {
        d.push_bulk_read(framed_xml(&cfg_2));
        d.push_bulk_read(framed_xml(&st_ready));
        d.push_bulk_read(ack_xml(0));
        d.push_bulk_read(ack_xml(0));
        d.push_bulk_read(framed_xml(&sample_status_xml("ERROR", "IDLE", "DOOR OPEN")));
    });
    let (err_dispatch, err_blob) = build_vc500w_job("vc-door-open", &key, 1, "2");
    let err_res = mgr.execute_job(&err_dispatch, &err_blob, None).await;
    assert_eq!(err_res.outcome, JobOutcome::Uncertain);
    assert_eq!(err_res.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(err_res.confirmed_pages, 0);
    assert_eq!(err_res.transmitted_pages, Some(1));
    assert!(err_res.final_raw_status_b64.is_some());
}
