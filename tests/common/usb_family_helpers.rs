#![allow(dead_code)]

use crate::harness::{AgentTestServer, WsClient, ok_probe_result, recv_env, send_env};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::model::{Job, digest_hex};
use lp_agent_proto::{
    ErrorCode, IdentificationConfidence, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
    MessageBody, RawStatusFormat, ReportedDevice, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

pub fn usb_device(
    device_key: &str,
    pid: Option<u16>,
    adapter: Option<&str>,
    model: Option<&str>,
    confidence: IdentificationConfidence,
    editor_lite: bool,
) -> ReportedDevice {
    ReportedDevice {
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04F9),
        pid,
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: model.map(str::to_owned),
        serial: Some(format!("SN-{device_key}")),
        port_path: None,
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: model.map(str::to_owned),
        adapter: adapter.map(str::to_owned),
        protocol_family: None,
        editor_lite,
        identification_confidence: confidence,
        adapter_id: None,
        wifi_direct: None,
    }
}

pub fn job_confirmed_pages(job: &Job) -> Option<usize> {
    job.native.as_ref().and_then(|n| {
        n.recovery
            .as_ref()
            .and_then(|r| r.confirmed_completed_pages)
            .or(n.confirmed_pages)
    })
}

pub async fn download_and_verify_payload(
    srv: &AgentTestServer,
    agent_token: &str,
    dispatch: &JobDispatch,
) -> Vec<u8> {
    let resp = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .bearer_auth(agent_token)
        .header("X-Payload-Ticket", &dispatch.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.bytes().await.unwrap().to_vec();
    assert_eq!(bytes.len(), dispatch.payload_bytes);
    assert_eq!(digest_hex(&bytes), dispatch.payload_sha256);
    bytes
}

#[allow(clippy::too_many_arguments)]
pub async fn probe_usb_via_api(
    srv: &AgentTestServer,
    ws: &mut WsClient,
    printer_id: &str,
    expected_adapter: &str,
    raw: &[u8],
    format: RawStatusFormat,
    model_hint: &str,
    series_model: Option<(u8, u8)>,
) -> (StatusCode, Value) {
    let http = srv.admin(
        Method::POST,
        format!("/api/printers/{printer_id}/probe"),
        None,
    );
    let agent = async {
        let env = recv_env(ws).await;
        let req = match env.payload {
            MessageBody::DeviceProbe(r) => r,
            other => panic!("expected DeviceProbe, got {other:?}"),
        };
        assert_eq!(req.adapter.as_deref(), Some(expected_adapter));
        send_env(
            ws,
            env.req_id,
            ok_probe_result(req.device_key, raw, format, model_hint, series_model),
        )
        .await;
    };
    let (res, ()) = tokio::join!(http, agent);
    res
}

pub async fn submit_native_job_with_settings(
    srv: &AgentTestServer,
    printer_id: &str,
    pages: &[String],
    copies: u16,
    settings: Value,
    key: &str,
) -> (String, Value) {
    let (p_code, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer_id,
                "pages_base64": pages,
                "copies": copies,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(p_code, StatusCode::OK, "{preview}");
    let (c_code, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer_id,
                "name": format!("USB Job {key}"),
                "pages_base64": pages,
                "copies": copies,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": key,
            })),
        )
        .await;
    assert_eq!(c_code, StatusCode::CREATED, "{job}");
    (job["job"]["id"].as_str().unwrap().to_owned(), preview)
}

pub async fn send_progress(
    ws: &mut WsClient,
    job_id: &str,
    device_key: &str,
    phase: JobPhase,
    confirmed_pages: usize,
    transmitted_pages: usize,
    total_pages: usize,
) {
    send_env(
        ws,
        None,
        MessageBody::JobProgress(JobProgress {
            job_id: job_id.into(),
            device_key: device_key.into(),
            phase,
            confirmed_pages,
            transmitted_pages,
            total_pages,
            raw_status_b64: None,
            detail: None,
        }),
    )
    .await;
}

#[allow(clippy::too_many_arguments)]
pub async fn send_result(
    ws: &mut WsClient,
    job_id: &str,
    device_key: &str,
    outcome: JobOutcome,
    busy: bool,
    confirmed_pages: usize,
    transmitted_pages: Option<usize>,
    total_pages: usize,
    error_code: Option<ErrorCode>,
    message: Option<&str>,
    final_raw: Option<&[u8]>,
) {
    send_env(
        ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_id.into(),
            device_key: device_key.into(),
            outcome,
            busy,
            confirmed_pages,
            transmitted_pages,
            total_pages,
            error_code,
            message: message.map(str::to_owned),
            final_raw_status_b64: final_raw.map(|b| STANDARD.encode(b)),
        }),
    )
    .await;
}
