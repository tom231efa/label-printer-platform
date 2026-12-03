//! Epson LabelWorks Bluetooth Classic (SPP / RFCOMM) session logic:
//! - Generation 1 (`Q`): fixed 64-byte ASCII `@BDC ST...0xFF` frames without `PP` (`StatusMotionOnly`).
//! - Generation 2 (`I`): dynamic `@BDC ST2\r\n` + LE16 length frames wrapping 78-byte binary status
//!   with `PP` (`PageCounter`).
//!
//! Official Bluetooth Classic protocol rules:
//! - Bluetooth Classic has no USB EP0 ownership lock.
//! - Routine in-band `!` soft reset is NEVER sent during normal Bluetooth print jobs.

use crate::{
    channel::{ByteChannel, ChannelError, ChannelResult, write_all},
    session::{
        DeviceManager, emit_progress, encode_b64,
        epson_common::{
            EpsonGroupCompletion, same_epson_media, validate_epson_groups, validate_epson_pre_start,
        },
        job_pre_start_err, job_uncertain, probe_err,
    },
    state::unix_now,
};
use lp_agent_proto::{
    DeviceProbeResult, EpsonBtClassicPlan, EpsonBtStatusProtocol, EpsonCompletionMode,
    EpsonRawStatus, ErrorCode, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
    RawStatusFormat, epson_bdc_st2_frame_len, parse_epson_ascii_bdc_st, parse_epson_bdc_st2,
};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

/// In-band Gen1 `Q` single query / auto-push disable (`1B 7B 05 51 00 00 51 7D`).
pub(crate) const EPSON_BT_Q_SINGLE: [u8; 8] = [0x1B, 0x7B, 0x05, 0x51, 0x00, 0x00, 0x51, 0x7D];
/// In-band Gen1 `Q` auto-push enable at 500 ms (`1B 7B 05 51 05 00 56 7D`).
pub(crate) const EPSON_BT_Q_STREAM_ON: [u8; 8] = [0x1B, 0x7B, 0x05, 0x51, 0x05, 0x00, 0x56, 0x7D];
/// In-band Gen2 `I` single query / auto-push disable (`1B 7B 05 49 00 00 49 7D`).
pub(crate) const EPSON_BT_I_SINGLE: [u8; 8] = [0x1B, 0x7B, 0x05, 0x49, 0x00, 0x00, 0x49, 0x7D];
/// In-band Gen2 `I` auto-push enable at 500 ms (`1B 7B 05 49 05 00 4E 7D`).
pub(crate) const EPSON_BT_I_STREAM_ON: [u8; 8] = [0x1B, 0x7B, 0x05, 0x49, 0x05, 0x00, 0x4E, 0x7D];

const READ_CHUNK_LEN: usize = 256;
const MAX_STALE_DRAIN_READS: usize = 8;
const MAX_BDC_ST2_FRAME_LEN: usize = 256;
const GEN1_FRAME_LEN: usize = 64;
const GEN1_MAGIC: &[u8; 7] = b"@BDC ST";
const GEN2_MAGIC: &[u8; 10] = b"@BDC ST2\r\n";

fn single_query_cmd(protocol: EpsonBtStatusProtocol) -> &'static [u8; 8] {
    match protocol {
        EpsonBtStatusProtocol::Gen1Q => &EPSON_BT_Q_SINGLE,
        EpsonBtStatusProtocol::Gen2I => &EPSON_BT_I_SINGLE,
    }
}

fn stream_on_cmd(protocol: EpsonBtStatusProtocol) -> &'static [u8; 8] {
    match protocol {
        EpsonBtStatusProtocol::Gen1Q => &EPSON_BT_Q_STREAM_ON,
        EpsonBtStatusProtocol::Gen2I => &EPSON_BT_I_STREAM_ON,
    }
}

fn raw_format_for(protocol: EpsonBtStatusProtocol) -> RawStatusFormat {
    match protocol {
        EpsonBtStatusProtocol::Gen1Q => RawStatusFormat::EpsonAsciiBdcSt,
        EpsonBtStatusProtocol::Gen2I => RawStatusFormat::EpsonBdcSt2,
    }
}

/// Buffered streaming frame reader for Epson Bluetooth Classic status responses.
///
/// Handles split RFCOMM chunks, coalesced frames, leading noise, fixed 64-byte `@BDC ST...0xFF`
/// frames (`Gen1Q`), and dynamic `12 + declared_len` `@BDC ST2\r\n` frames (`Gen2I`, 91B or 92B).
pub(crate) struct EpsonBtFrameReader {
    protocol: EpsonBtStatusProtocol,
    buf: Vec<u8>,
}

impl EpsonBtFrameReader {
    pub(crate) fn new(protocol: EpsonBtStatusProtocol) -> Self {
        Self {
            protocol,
            buf: Vec::with_capacity(READ_CHUNK_LEN),
        }
    }

    pub(crate) async fn drain_stale(
        &mut self,
        channel: &mut dyn ByteChannel,
        drain_timeout: Duration,
    ) {
        self.buf.clear();
        if drain_timeout.is_zero() {
            return;
        }
        for _ in 0..MAX_STALE_DRAIN_READS {
            match channel.read(READ_CHUNK_LEN, drain_timeout).await {
                Ok(chunk) if !chunk.is_empty() => continue,
                Ok(_) | Err(ChannelError::Timeout) => break,
                Err(_) => break,
            }
        }
    }

    pub(crate) async fn next_frame(
        &mut self,
        channel: &mut dyn ByteChannel,
        deadline: Instant,
    ) -> ChannelResult<(Vec<u8>, EpsonRawStatus)> {
        loop {
            if let Some(frame) = self.extract_frame() {
                return Ok(frame);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ChannelError::Timeout);
            };
            if remaining.is_zero() {
                return Err(ChannelError::Timeout);
            }
            let chunk = channel.read(READ_CHUNK_LEN, remaining).await?;
            if !chunk.is_empty() {
                self.buf.extend_from_slice(&chunk);
            }
        }
    }

    fn extract_frame(&mut self) -> Option<(Vec<u8>, EpsonRawStatus)> {
        match self.protocol {
            EpsonBtStatusProtocol::Gen1Q => self.extract_gen1(),
            EpsonBtStatusProtocol::Gen2I => self.extract_gen2(),
        }
    }

    fn extract_gen1(&mut self) -> Option<(Vec<u8>, EpsonRawStatus)> {
        loop {
            let pos = find_subslice(&self.buf, GEN1_MAGIC)?;
            if pos > 0 {
                self.buf.drain(..pos);
            }
            if self.buf.len() < GEN1_FRAME_LEN {
                return None;
            }
            let candidate = &self.buf[..GEN1_FRAME_LEN];
            if let Ok(parsed) = parse_epson_ascii_bdc_st(candidate) {
                let raw = self.buf.drain(..GEN1_FRAME_LEN).collect();
                return Some((raw, parsed));
            }
            // Corrupt header or missing 0xFF terminator: advance past '@' and resynchronize.
            self.buf.drain(..1);
        }
    }

    fn extract_gen2(&mut self) -> Option<(Vec<u8>, EpsonRawStatus)> {
        loop {
            let pos = find_subslice(&self.buf, GEN2_MAGIC)?;
            if pos > 0 {
                self.buf.drain(..pos);
            }
            if self.buf.len() < 12 {
                return None;
            }
            match epson_bdc_st2_frame_len(&self.buf[..12]) {
                Ok(total) if total <= MAX_BDC_ST2_FRAME_LEN => {
                    if self.buf.len() < total {
                        return None;
                    }
                    if let Ok(parsed) = parse_epson_bdc_st2(&self.buf[..total]) {
                        let raw = self.buf.drain(..total).collect();
                        return Some((raw, parsed));
                    }
                    self.buf.drain(..1);
                }
                _ => {
                    // Declared length invalid or implausibly large: advance and resynchronize.
                    self.buf.drain(..1);
                }
            }
        }
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

async fn query_epson_bt_status(
    channel: &mut dyn ByteChannel,
    reader: &mut EpsonBtFrameReader,
    protocol: EpsonBtStatusProtocol,
    timeout: Duration,
    drain_timeout: Duration,
) -> ChannelResult<(Vec<u8>, EpsonRawStatus)> {
    reader.drain_stale(channel, drain_timeout).await;
    let deadline = Instant::now() + timeout;
    write_all(channel, single_query_cmd(protocol), timeout).await?;
    reader.next_frame(channel, deadline).await
}

/// Sends a single read-only in-band `Q 00 00` or `I 00 00` status query (auto-push off, never `!`
/// reset) over an open Bluetooth Classic channel and validates the returned status frame.
pub(crate) async fn query_epson_bt_status_readonly(
    channel: &mut dyn ByteChannel,
    protocol: EpsonBtStatusProtocol,
    timeout: Duration,
    drain_timeout: Duration,
) -> ChannelResult<(Vec<u8>, EpsonRawStatus)> {
    let mut reader = EpsonBtFrameReader::new(protocol);
    query_epson_bt_status(channel, &mut reader, protocol, timeout, drain_timeout).await
}

/// Executes a read-only in-band `Q` or `I` status probe over an open Bluetooth Classic channel.
pub(crate) async fn probe_epson_bt_channel(
    channel: &mut dyn ByteChannel,
    device_key: &str,
    protocol: EpsonBtStatusProtocol,
    model_hint: Option<String>,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    let (raw, _status) =
        match query_epson_bt_status_readonly(channel, protocol, timeout, drain_timeout).await {
            Ok(res) => res,
            Err(err) => return probe_err(device_key, err.to_error_code(), err.to_string()),
        };
    DeviceProbeResult {
        device_key: device_key.to_owned(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(encode_b64(&raw)),
        raw_media_chip_b64: None,
        status_format: Some(raw_format_for(protocol)),
        model_hint,
        series_code: None,
        model_code: None,
        editor_lite: false,
        observed_at: unix_now(),
    }
}

/// Executes an Epson Bluetooth Classic print job over an open RFCOMM [`ByteChannel`].
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_epson_bt_job_on_channel(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    dispatch: &JobDispatch,
    plan: &EpsonBtClassicPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if plan.status_protocol == EpsonBtStatusProtocol::Gen1Q
        && plan.completion_mode == EpsonCompletionMode::PageCounter
    {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "该蓝牙机型不支持计数完成模式",
            None,
        );
    }
    if let Err((code, msg)) =
        validate_epson_groups(&plan.groups, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }

    if plan.post_connect_delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(plan.post_connect_delay_ms)).await;
    }

    let status_timeout = Duration::from_millis(plan.status_timeout_ms.max(100));
    let completion_timeout = Duration::from_millis(plan.completion_timeout_ms.max(100));
    let drain_timeout = manager.config().bt_status_drain_timeout;
    let mut reader = EpsonBtFrameReader::new(plan.status_protocol);

    // 1. Pre-start read-only in-band status query (no EP0 lock, no `!` soft reset).
    let (mut cur_raw, mut cur_status) = match query_epson_bt_status(
        channel,
        &mut reader,
        plan.status_protocol,
        status_timeout,
        drain_timeout,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            return job_pre_start_err(
                dispatch,
                err == ChannelError::Busy,
                err.to_error_code(),
                err.to_string(),
                None,
            );
        }
    };

    if let Err((code, busy, msg)) =
        validate_epson_pre_start(&cur_status, dispatch.expected_media.as_ref())
    {
        return job_pre_start_err(dispatch, busy, code, msg, Some(&cur_raw));
    }

    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::PreCheckPassed,
        0,
        0,
        Some(&cur_raw),
        None,
    );

    // 2. Persist irreversible write-started marker before any stream toggle or print bytes.
    if let Err(err) = manager.journal().mark_writing_started(
        &dispatch.job_id,
        dispatch.transport,
        &dispatch.device_key,
        dispatch.total_pages,
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InternalError,
            err.to_string(),
            Some(&cur_raw),
        );
    }
    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::WritingStarted,
        0,
        1,
        None,
        None,
    );

    // 3. Enable in-band periodic status notifications (`Q 05 00` or `I 05 00`).
    if let Err(err) = write_all(channel, stream_on_cmd(plan.status_protocol), status_timeout).await
    {
        return job_uncertain(
            dispatch,
            0,
            1,
            err.to_error_code(),
            "开启蓝牙状态推送失败",
            Some(&cur_raw),
        );
    }

    let chunk_size = plan.chunk_size.max(64);
    let mut confirmed_pages: usize = 0;

    // 4. Stream each group and await in-band pushed status completion.
    for group in &plan.groups {
        let group_pages = usize::from(group.expected_pages);
        let transmitted = confirmed_pages + group_pages;
        let baseline_pp = cur_status.completed_pages.unwrap_or(0);
        let group_bytes = &payload[group.offset..group.offset + group.len];

        for chunk in group_bytes.chunks(chunk_size) {
            if let Err(err) = write_all(channel, chunk, completion_timeout).await {
                best_effort_stop_stream(channel, plan.status_protocol, &err, status_timeout).await;
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    err.to_error_code(),
                    "发送打印数据失败",
                    Some(&cur_raw),
                );
            }
        }

        match wait_epson_bt_group_completion(
            channel,
            &mut reader,
            plan.completion_mode,
            group.expected_pages,
            baseline_pp,
            &cur_status,
            completion_timeout,
        )
        .await
        {
            Ok((raw, status)) => {
                cur_raw = raw;
                cur_status = status;
                confirmed_pages += group_pages;
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::GroupConfirmed,
                    confirmed_pages,
                    transmitted,
                    Some(&cur_raw),
                    None,
                );
            }
            Err((code, msg, partial_confirmed, observed_raw, detached)) => {
                if let Some(raw) = observed_raw {
                    cur_raw = raw;
                }
                if !detached {
                    let _ = write_all(
                        channel,
                        single_query_cmd(plan.status_protocol),
                        status_timeout.min(Duration::from_secs(2)),
                    )
                    .await;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages + partial_confirmed,
                    transmitted,
                    code,
                    msg,
                    Some(&cur_raw),
                );
            }
        }
    }

    // 5. Turn off periodic status push (`Q 00 00` or `I 00 00`) cleanly before closing.
    let _ = write_all(
        channel,
        single_query_cmd(plan.status_protocol),
        status_timeout.min(Duration::from_secs(2)),
    )
    .await;

    if plan.pre_close_delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(plan.pre_close_delay_ms)).await;
    }

    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::Completed,
        busy: false,
        confirmed_pages,
        transmitted_pages: Some(dispatch.total_pages),
        total_pages: dispatch.total_pages,
        error_code: None,
        message: None,
        final_raw_status_b64: Some(encode_b64(&cur_raw)),
    }
}

async fn best_effort_stop_stream(
    channel: &mut dyn ByteChannel,
    protocol: EpsonBtStatusProtocol,
    err: &ChannelError,
    timeout: Duration,
) {
    if !matches!(err, ChannelError::Detached) {
        let _ = write_all(
            channel,
            single_query_cmd(protocol),
            timeout.min(Duration::from_secs(2)),
        )
        .await;
    }
}

async fn wait_epson_bt_group_completion(
    channel: &mut dyn ByteChannel,
    reader: &mut EpsonBtFrameReader,
    mode: EpsonCompletionMode,
    expected_pages: u16,
    baseline_pp: u16,
    baseline_media: &EpsonRawStatus,
    timeout: Duration,
) -> Result<(Vec<u8>, EpsonRawStatus), (ErrorCode, String, usize, Option<Vec<u8>>, bool)> {
    let deadline = Instant::now() + timeout;
    let mut tracker = EpsonGroupCompletion::new(mode, expected_pages, baseline_pp);
    let mut last_raw: Option<Vec<u8>> = None;

    for _ in 0..512 {
        let (raw, status) = match reader.next_frame(channel, deadline).await {
            Ok(res) => res,
            Err(err) => {
                let detached = matches!(err, ChannelError::Detached);
                return Err((
                    err.to_error_code(),
                    err.to_string(),
                    tracker.confirmed_pages(),
                    last_raw,
                    detached,
                ));
            }
        };
        last_raw = Some(raw.clone());

        match tracker.observe(&status) {
            Ok(true) => {
                if !same_epson_media(baseline_media, &status) {
                    return Err((
                        ErrorCode::MediaChanged,
                        "打印期间耗材变化".into(),
                        tracker.confirmed_pages(),
                        Some(raw),
                        false,
                    ));
                }
                return Ok((raw, status));
            }
            Ok(false) => {
                if !same_epson_media(baseline_media, &status) {
                    return Err((
                        ErrorCode::MediaChanged,
                        "打印期间耗材变化".into(),
                        tracker.confirmed_pages(),
                        Some(raw),
                        false,
                    ));
                }
            }
            Err((code, msg)) => {
                return Err((code, msg, tracker.confirmed_pages(), Some(raw), false));
            }
        }
    }

    Err((
        ErrorCode::DeviceTimeout,
        "等待打印完成超时".into(),
        tracker.confirmed_pages(),
        last_raw,
        false,
    ))
}
