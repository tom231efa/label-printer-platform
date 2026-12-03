//! Shared helper constructors and error mappings for the device session modules.

use crate::{agent_debug, agent_info, session::DeviceManager, state::unix_now, usb::UsbError};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::{
    ActiveJobSnapshot, DeviceCancelResult, DeviceProbeResult, DeviceSettingsResult,
    DeviceTapeFeedResult, ErrorCode, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

pub(crate) fn encode_b64(bytes: &[u8]) -> String {
    BASE64.encode(bytes)
}

pub(crate) fn verify_sha256_hex(data: &[u8], expected_hex: &str) -> bool {
    let actual: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    actual.eq_ignore_ascii_case(expected_hex.trim())
}

pub(crate) fn map_usb_error(err: &UsbError) -> ErrorCode {
    match err {
        UsbError::NotFound => ErrorCode::DeviceNotFound,
        UsbError::NotWhitelisted => ErrorCode::DeviceNotWhitelisted,
        UsbError::Busy => ErrorCode::DeviceBusyExternal,
        UsbError::Detached => ErrorCode::DeviceDetached,
        UsbError::Timeout => ErrorCode::DeviceTimeout,
        UsbError::Unsupported(_) => ErrorCode::UnsupportedOperation,
        UsbError::PermissionDenied
        | UsbError::Stall
        | UsbError::ShortWrite { .. }
        | UsbError::Io(_) => ErrorCode::DeviceIoError,
    }
}

pub(crate) fn probe_err(
    device_key: &str,
    code: ErrorCode,
    message: impl Into<String>,
) -> DeviceProbeResult {
    DeviceProbeResult {
        device_key: device_key.to_owned(),
        ok: false,
        error_code: Some(code),
        error_message: Some(message.into()),
        raw_status_b64: None,
        raw_media_chip_b64: None,
        status_format: None,
        model_hint: None,
        series_code: None,
        model_code: None,
        editor_lite: false,
        observed_at: unix_now(),
    }
}

pub(crate) fn cancel_err(
    device_key: &str,
    code: ErrorCode,
    message: impl Into<String>,
) -> DeviceCancelResult {
    DeviceCancelResult {
        device_key: device_key.to_owned(),
        ok: false,
        error_code: Some(code),
        error_message: Some(message.into()),
    }
}

pub(crate) fn job_pre_start_err(
    dispatch: &JobDispatch,
    busy: bool,
    code: ErrorCode,
    message: impl Into<String>,
    raw_status: Option<&[u8]>,
) -> JobResult {
    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::PreStartFailed,
        busy,
        confirmed_pages: 0,
        transmitted_pages: Some(0),
        total_pages: dispatch.total_pages,
        error_code: Some(code),
        message: Some(message.into()),
        final_raw_status_b64: raw_status.map(encode_b64),
    }
}

pub(crate) fn job_uncertain(
    dispatch: &JobDispatch,
    confirmed_pages: usize,
    transmitted_pages: usize,
    code: ErrorCode,
    message: impl Into<String>,
    raw_status: Option<&[u8]>,
) -> JobResult {
    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::Uncertain,
        busy: false,
        confirmed_pages,
        transmitted_pages: Some(transmitted_pages),
        total_pages: dispatch.total_pages,
        error_code: Some(code),
        message: Some(message.into()),
        final_raw_status_b64: raw_status.map(encode_b64),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_progress(
    manager: &DeviceManager,
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    dispatch: &JobDispatch,
    phase: JobPhase,
    confirmed_pages: usize,
    transmitted_pages: usize,
    raw_status: Option<&[u8]>,
    detail: Option<String>,
) {
    manager.update_active_job(ActiveJobSnapshot {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        phase,
        confirmed_pages,
        transmitted_pages,
        total_pages: dispatch.total_pages,
        transport: Some(dispatch.transport),
        adapter_id: manager.known_adapter_id(dispatch.transport, &dispatch.device_key),
    });
    match phase {
        JobPhase::PreCheckPassed => {
            agent_info!(
                "job",
                "作业预检通过 job_id={} device={}",
                dispatch.job_id,
                dispatch.device_key
            );
        }
        JobPhase::WritingStarted => {
            agent_info!(
                "job",
                "作业开始写入设备 job_id={} device={} transmitted={}/{}",
                dispatch.job_id,
                dispatch.device_key,
                transmitted_pages,
                dispatch.total_pages
            );
        }
        JobPhase::PageConfirmed => {
            agent_info!(
                "job",
                "页面确认完成 job_id={} device={} confirmed={}/{} transmitted={}",
                dispatch.job_id,
                dispatch.device_key,
                confirmed_pages,
                dispatch.total_pages,
                transmitted_pages
            );
        }
        JobPhase::GroupConfirmed => {
            agent_info!(
                "job",
                "打印组确认完成 job_id={} device={} confirmed={}/{} transmitted={}",
                dispatch.job_id,
                dispatch.device_key,
                confirmed_pages,
                dispatch.total_pages,
                transmitted_pages
            );
        }
        JobPhase::WaitingHardware => {
            agent_debug!(
                "job",
                "等待打印机状态 job_id={} device={} confirmed={}/{} transmitted={}",
                dispatch.job_id,
                dispatch.device_key,
                confirmed_pages,
                dispatch.total_pages,
                transmitted_pages
            );
        }
        JobPhase::PayloadFetched => {}
    }
    if let Some(tx) = progress_tx {
        let _ = tx.send(JobProgress {
            job_id: dispatch.job_id.clone(),
            device_key: dispatch.device_key.clone(),
            phase,
            confirmed_pages,
            transmitted_pages,
            total_pages: dispatch.total_pages,
            raw_status_b64: raw_status.map(encode_b64),
            detail,
        });
    }
}

pub(crate) fn tape_feed_err(
    device_key: &str,
    code: ErrorCode,
    message: impl Into<String>,
) -> DeviceTapeFeedResult {
    DeviceTapeFeedResult {
        device_key: device_key.to_owned(),
        ok: false,
        error_code: Some(code),
        error_message: Some(message.into()),
        final_raw_status_b64: None,
    }
}

pub(crate) fn settings_err(
    device_key: &str,
    code: ErrorCode,
    message: impl Into<String>,
) -> DeviceSettingsResult {
    DeviceSettingsResult {
        device_key: device_key.to_owned(),
        ok: false,
        error_code: Some(code),
        error_message: Some(message.into()),
        values: Vec::new(),
        writes: Vec::new(),
        final_raw_status_b64: None,
    }
}
