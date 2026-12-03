//! Network transport over TCP 9100 for Brother VC-500W full-color ZINK label printers.
//!
//! Follows official application wire behavior strictly while preserving platform safety invariants:
//! - Per-device serialization lock prevents overlapping TCP 9100 sessions to the same endpoint.
//! - Every `/config.xml` query, `/status.xml` query, and physical `<print>` label uses its own
//!   short-lived TCP 9100 connection (no `<lock>` command, no connection reuse across jobs).
//! - Single-label flow: open TCP 9100 -> send `<print>` XML -> read 1st ACK (`<= 5 s`; retry on
//!   `Busy` up to 10 times; check `/config.xml` empty cassette on `PerErr(3)` for `NoMedia`) ->
//!   immediately write raw RGB24 in 4096 B chunks with zero pre-delay -> read 2nd ACK (`<= 30 s`)
//!   -> close TCP 9100 immediately -> poll `/status.xml` every `500 ms` with the two-phase
//!   stale-`SUCCESS` guard -> on recoverable errors poll every `1000 ms` up to `300 s`.
//! - **Platform safety tightening**: once raw RGB bytes have started writing for a physical label,
//!   the transport NEVER auto-resends that label (even if recovery returns to `READY FOR PRINT` or
//!   disconnects mid-print); it returns `PrintFailure::Uncertain` with exact `confirmed_pages` and
//!   `transmitted_pages` for manual verification.
//! - **Cancellation**: purely client-side (no wire cancel bytes exist); wakes promptly during
//!   sleeps and I/O and prevents any subsequent label from being sent.
pub use super::io::{VC500W_WRITE_CHUNK_BYTES, Vc500wCancelToken, Vc500wLinkTimeouts};
use super::{
    config::Vc500wConfig,
    encoding::{Vc500wEncodedJob, Vc500wPageInput, Vc500wPrintOptions, encode_job},
    io::{
        connect_tcp, device_lock, fail_job, fetch_config_unlocked, fetch_status_unlocked,
        is_cancelled, pre_start_error, read_ack, run_or_cancel, sleep_or_cancel, socket_address,
        uncertain_error, write_all_flushed, write_rgb_chunked,
    },
    status::{
        self, Vc500wCompletionStep, Vc500wCompletionTracker, Vc500wJobStage, Vc500wStatus,
        Vc500wStatusSummary,
    },
    xml::Vc500wAckCode,
};
use anyhow::{Result, ensure};
use std::net::SocketAddr;
use tokio::time::Instant;

/// Combined read-only probe result (`/config.xml` + `/status.xml` + decoded summary).
#[derive(Debug, Clone, PartialEq)]
pub struct Vc500wProbeSnapshot {
    pub config: Vc500wConfig,
    pub status: Vc500wStatus,
    pub summary: Vc500wStatusSummary,
}

/// Confirmed outcome of a completed VC-500W print job.
#[derive(Debug, Clone, PartialEq)]
pub struct Vc500wPrintOutcome {
    pub total_pages: usize,
    pub completed_pages: usize,
    pub final_status: Vc500wStatus,
    pub final_summary: Vc500wStatusSummary,
}

/// Read-only `/config.xml` query over one short TCP 9100 connection (serialized per endpoint).
pub async fn probe_config(endpoint: &str) -> Result<Vc500wConfig> {
    let address = socket_address(endpoint)?;
    probe_config_at(address, Vc500wLinkTimeouts::DEFAULT).await
}

/// Read-only `/status.xml` query over one short TCP 9100 connection (serialized per endpoint).
pub async fn probe_status(endpoint: &str) -> Result<Vc500wStatus> {
    let address = socket_address(endpoint)?;
    probe_status_at(address, Vc500wLinkTimeouts::DEFAULT).await
}

/// Read-only combined `/config.xml` + `/status.xml` probe over two sequential short TCP 9100
/// connections held under one per-endpoint serialization lock.
pub async fn probe(endpoint: &str) -> Result<Vc500wProbeSnapshot> {
    let address = socket_address(endpoint)?;
    probe_at(address, Vc500wLinkTimeouts::DEFAULT).await
}

pub(crate) async fn probe_config_at(
    address: SocketAddr,
    timeouts: Vc500wLinkTimeouts,
) -> Result<Vc500wConfig> {
    let lock = device_lock(address);
    let _guard = lock.lock().await;
    fetch_config_unlocked(address, timeouts).await
}

pub(crate) async fn probe_status_at(
    address: SocketAddr,
    timeouts: Vc500wLinkTimeouts,
) -> Result<Vc500wStatus> {
    let lock = device_lock(address);
    let _guard = lock.lock().await;
    fetch_status_unlocked(address, timeouts).await
}

pub(crate) async fn probe_at(
    address: SocketAddr,
    timeouts: Vc500wLinkTimeouts,
) -> Result<Vc500wProbeSnapshot> {
    let lock = device_lock(address);
    let _guard = lock.lock().await;
    let config = fetch_config_unlocked(address, timeouts).await?;
    let status = fetch_status_unlocked(address, timeouts).await?;
    let summary = status::summarize(&status, Some(&config));
    Ok(Vc500wProbeSnapshot {
        config,
        status,
        summary,
    })
}

/// Probes live `/config.xml` + `/status.xml`, encodes `pages` against the live device resolution
/// and loaded CZ roll, and transmits every physical label with full completion confirmation.
pub async fn print_job(
    endpoint: &str,
    pages: &[Vc500wPageInput<'_>],
    options: &Vc500wPrintOptions,
    cancel: Option<&Vc500wCancelToken>,
) -> Result<Vc500wPrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    print_job_inner(
        address,
        pages,
        options,
        None,
        Vc500wLinkTimeouts::DEFAULT,
        cancel,
    )
    .await
}

/// Probes live `/config.xml` + `/status.xml`, verifies the loaded `<cassette_type>` matches
/// `expected_cassette_type` before any bytes are written, encodes `pages`, and prints.
pub async fn print_job_with_expected_cassette(
    endpoint: &str,
    pages: &[Vc500wPageInput<'_>],
    options: &Vc500wPrintOptions,
    expected_cassette_type: &str,
    cancel: Option<&Vc500wCancelToken>,
) -> Result<Vc500wPrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    print_job_inner(
        address,
        pages,
        options,
        Some(expected_cassette_type),
        Vc500wLinkTimeouts::DEFAULT,
        cancel,
    )
    .await
}

/// Transmits a pre-encoded [`Vc500wEncodedJob`] over TCP 9100 with pre-send readiness check,
/// per-label short connections, completion polling, and error/cancel handling.
pub async fn print_encoded_job(
    endpoint: &str,
    job: &Vc500wEncodedJob,
    cancel: Option<&Vc500wCancelToken>,
) -> Result<Vc500wPrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    print_encoded_job_at(address, job, None, Vc500wLinkTimeouts::DEFAULT, cancel).await
}

#[cfg(test)]
pub(crate) async fn print_job_at(
    address: SocketAddr,
    pages: &[Vc500wPageInput<'_>],
    options: &Vc500wPrintOptions,
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> Result<Vc500wPrintOutcome> {
    print_job_inner(address, pages, options, None, timeouts, cancel).await
}

async fn print_job_inner(
    address: SocketAddr,
    pages: &[Vc500wPageInput<'_>],
    options: &Vc500wPrintOptions,
    expected_cassette_type: Option<&str>,
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> Result<Vc500wPrintOutcome> {
    options
        .validate()
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    if pages.is_empty() {
        return Err(pre_start_error("缺少打印内容", false, None, None));
    }
    if is_cancelled(cancel) {
        return Err(pre_start_error("打印已取消", false, None, None));
    }

    let lock = device_lock(address);
    let _guard = run_or_cancel(cancel, lock.lock())
        .await
        .map_err(|()| pre_start_error("打印已取消", false, None, None))?;
    if is_cancelled(cancel) {
        return Err(pre_start_error("打印已取消", false, None, None));
    }

    let config = run_or_cancel(cancel, fetch_config_unlocked(address, timeouts))
        .await
        .map_err(|()| pre_start_error("打印已取消", false, None, None))?
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    let initial_status = run_or_cancel(cancel, fetch_status_unlocked(address, timeouts))
        .await
        .map_err(|()| pre_start_error("打印已取消", false, None, None))?
        .map_err(|e| pre_start_error(e.to_string(), false, None, Some(&config)))?;

    let eval = status::evaluate(&initial_status, Some(&config));
    if eval.blocking {
        return Err(pre_start_error(
            eval.short_error(),
            eval.recoverable_busy,
            Some(&initial_status),
            Some(&config),
        ));
    }
    if let Some(expected) = expected_cassette_type
        && config.media_feature.cassette_type.as_deref() != Some(expected)
    {
        return Err(pre_start_error(
            "装载标签卷与预览不符，请重新同步",
            false,
            Some(&initial_status),
            Some(&config),
        ));
    }

    let job = encode_job(&config, pages, options)
        .map_err(|e| pre_start_error(e.to_string(), false, Some(&initial_status), Some(&config)))?;
    dispatch_job_locked(
        address,
        &job,
        Some(&config),
        Some(initial_status),
        timeouts,
        cancel,
    )
    .await
}

pub(crate) async fn print_encoded_job_at(
    address: SocketAddr,
    job: &Vc500wEncodedJob,
    config: Option<&Vc500wConfig>,
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> Result<Vc500wPrintOutcome> {
    if job.total_dispatches() == 0 {
        return Err(pre_start_error("缺少打印内容", false, None, config));
    }
    if is_cancelled(cancel) {
        return Err(pre_start_error("打印已取消", false, None, config));
    }

    let lock = device_lock(address);
    let _guard = run_or_cancel(cancel, lock.lock())
        .await
        .map_err(|()| pre_start_error("打印已取消", false, None, config))?;
    if is_cancelled(cancel) {
        return Err(pre_start_error("打印已取消", false, None, config));
    }

    let initial_status = run_or_cancel(cancel, fetch_status_unlocked(address, timeouts))
        .await
        .map_err(|()| pre_start_error("打印已取消", false, None, config))?
        .map_err(|e| pre_start_error(e.to_string(), false, None, config))?;
    let eval = status::evaluate(&initial_status, config);
    if eval.blocking {
        return Err(pre_start_error(
            eval.short_error(),
            eval.recoverable_busy,
            Some(&initial_status),
            config,
        ));
    }

    dispatch_job_locked(address, job, config, Some(initial_status), timeouts, cancel).await
}

enum SendAttemptResult {
    /// Both ACKs received (`code=0`) and TCP connection closed; payload is on device.
    PayloadAccepted,
    /// First `<print>` ACK returned `Busy(1)` before any pixel bytes were sent; safe to retry.
    BusyBeforePayload,
    /// Hard rejection before any pixel bytes were sent (e.g. `PerErr(3)`, connect error).
    RejectedBeforePayload {
        message: String,
        busy: bool,
        observed_config: Option<Box<Vc500wConfig>>,
    },
    /// Failure after raw RGB bytes began transmitting; physical output is uncertain.
    UncertainAfterPayload(String),
}

type WaitResult = std::result::Result<Vc500wStatus, (String, Option<Box<Vc500wStatus>>)>;

async fn dispatch_job_locked(
    address: SocketAddr,
    job: &Vc500wEncodedJob,
    config: Option<&Vc500wConfig>,
    initial_status: Option<Vc500wStatus>,
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> Result<Vc500wPrintOutcome> {
    let total = job.total_dispatches();
    let mut confirmed_pages = 0_usize;
    let mut transmitted_pages = 0_usize;
    let mut last_status = initial_status.unwrap_or_default();

    for index in 0..total {
        if is_cancelled(cancel) {
            return Err(fail_job(
                "打印已取消",
                false,
                confirmed_pages,
                transmitted_pages,
                total,
                Some(&last_status),
                config,
            ));
        }

        // Between consecutive labels of a multi-label batch, confirm the device is back to an
        // idle ready state (waiting through cooldown/manual-cut/busy gaps as needed).
        if index > 0 {
            match wait_ready_before_next_label(address, timeouts, cancel).await {
                Ok(ready_status) => last_status = ready_status,
                Err((msg, observed)) => {
                    return Err(fail_job(
                        msg,
                        false,
                        confirmed_pages,
                        transmitted_pages,
                        total,
                        observed.as_deref().or(Some(&last_status)),
                        config,
                    ));
                }
            }
        }

        let (xml_cmd, rgb_bytes) = job
            .dispatch_payload(index)
            .ok_or_else(|| anyhow::anyhow!("打印任务数据缺失"))?;

        // Send `<print>` XML -> 1st ACK (retry on Busy up to busy_send_retries before pixels) ->
        // stream raw RGB in 4096 B chunks -> 2nd ACK -> close TCP immediately.
        let mut busy_attempts = 0_usize;
        loop {
            if is_cancelled(cancel) {
                return Err(fail_job(
                    "打印已取消",
                    false,
                    confirmed_pages,
                    transmitted_pages,
                    total,
                    Some(&last_status),
                    config,
                ));
            }
            match send_single_label(address, xml_cmd, rgb_bytes, timeouts, cancel).await {
                SendAttemptResult::PayloadAccepted => {
                    transmitted_pages = index + 1;
                    break;
                }
                SendAttemptResult::BusyBeforePayload => {
                    busy_attempts += 1;
                    if busy_attempts >= timeouts.busy_send_retries.max(1) {
                        return Err(fail_job(
                            "设备忙碌",
                            true,
                            confirmed_pages,
                            transmitted_pages,
                            total,
                            Some(&last_status),
                            config,
                        ));
                    }
                    if sleep_or_cancel(timeouts.completion_poll, cancel).await {
                        return Err(fail_job(
                            "打印已取消",
                            false,
                            confirmed_pages,
                            transmitted_pages,
                            total,
                            Some(&last_status),
                            config,
                        ));
                    }
                }
                SendAttemptResult::RejectedBeforePayload {
                    message,
                    busy,
                    observed_config,
                } => {
                    return Err(fail_job(
                        message,
                        busy,
                        confirmed_pages,
                        transmitted_pages,
                        total,
                        Some(&last_status),
                        observed_config.as_deref().or(config),
                    ));
                }
                SendAttemptResult::UncertainAfterPayload(message) => {
                    transmitted_pages = index + 1;
                    return Err(uncertain_error(
                        message,
                        confirmed_pages,
                        transmitted_pages,
                        total,
                        Some(&last_status),
                        config,
                    ));
                }
            }
        }

        // Poll `/status.xml` every 500 ms using the official two-phase stale-SUCCESS guard.
        match wait_label_completion(address, timeouts, cancel).await {
            Ok(done_status) => {
                confirmed_pages += 1;
                last_status = done_status;
            }
            Err((message, observed)) => {
                return Err(uncertain_error(
                    message,
                    confirmed_pages,
                    transmitted_pages,
                    total,
                    observed.as_deref().or(Some(&last_status)),
                    config,
                ));
            }
        }
    }

    let final_summary = status::summarize(&last_status, config);
    Ok(Vc500wPrintOutcome {
        total_pages: total,
        completed_pages: confirmed_pages,
        final_status: last_status,
        final_summary,
    })
}

async fn send_single_label(
    address: SocketAddr,
    xml_cmd: &str,
    rgb_bytes: &[u8],
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> SendAttemptResult {
    let mut stream = match run_or_cancel(cancel, connect_tcp(address, timeouts.connect)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(err)) => {
            return SendAttemptResult::RejectedBeforePayload {
                message: err.to_string(),
                busy: false,
                observed_config: None,
            };
        }
        Err(()) => {
            return SendAttemptResult::RejectedBeforePayload {
                message: "打印已取消".to_owned(),
                busy: false,
                observed_config: None,
            };
        }
    };

    // 1. Send `<print>` XML control frame.
    let write_xml_res = run_or_cancel(
        cancel,
        write_all_flushed(
            &mut stream,
            xml_cmd.as_bytes(),
            timeouts.write_chunk,
            "发送指令超时",
            "发送指令失败",
        ),
    )
    .await;
    match write_xml_res {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            drop(stream);
            return SendAttemptResult::RejectedBeforePayload {
                message: err.to_string(),
                busy: false,
                observed_config: None,
            };
        }
        Err(()) => {
            drop(stream);
            return SendAttemptResult::RejectedBeforePayload {
                message: "打印已取消".to_owned(),
                busy: false,
                observed_config: None,
            };
        }
    }

    // 2. Read 1st ACK (5 s timeout).
    let first_ack = match run_or_cancel(cancel, read_ack(&mut stream, timeouts.read_ack)).await {
        Ok(Ok(ack)) => ack,
        Ok(Err(err)) => {
            drop(stream);
            return SendAttemptResult::RejectedBeforePayload {
                message: err.to_string(),
                busy: false,
                observed_config: None,
            };
        }
        Err(()) => {
            drop(stream);
            return SendAttemptResult::RejectedBeforePayload {
                message: "打印已取消".to_owned(),
                busy: false,
                observed_config: None,
            };
        }
    };

    match first_ack.code {
        Vc500wAckCode::Ready => {}
        Vc500wAckCode::Busy => {
            drop(stream);
            return SendAttemptResult::BusyBeforePayload;
        }
        Vc500wAckCode::PermanentError => {
            // Close print socket first, then probe `/config.xml` to distinguish missing cassette
            // (`NoMedia`) from other permanent errors, matching official application behavior.
            drop(stream);
            if let Ok(Ok(cfg)) =
                run_or_cancel(cancel, fetch_config_unlocked(address, timeouts)).await
            {
                let empty_cassette = cfg
                    .media_feature
                    .cassette_type
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty());
                if empty_cassette {
                    return SendAttemptResult::RejectedBeforePayload {
                        message: "未装标签卷".to_owned(),
                        busy: false,
                        observed_config: Some(Box::new(cfg)),
                    };
                }
                return SendAttemptResult::RejectedBeforePayload {
                    message: first_ack.code.label().to_owned(),
                    busy: false,
                    observed_config: Some(Box::new(cfg)),
                };
            }
            return SendAttemptResult::RejectedBeforePayload {
                message: first_ack.code.label().to_owned(),
                busy: false,
                observed_config: None,
            };
        }
        Vc500wAckCode::TemporaryError => {
            drop(stream);
            return SendAttemptResult::RejectedBeforePayload {
                message: first_ack.code.label().to_owned(),
                busy: true,
                observed_config: None,
            };
        }
        Vc500wAckCode::OtherError(_) => {
            drop(stream);
            return SendAttemptResult::RejectedBeforePayload {
                message: first_ack.code.label().to_owned(),
                busy: false,
                observed_config: None,
            };
        }
    }

    // 3. Zero-delay 4096 B chunked raw RGB write (point of no return for this physical label).
    match run_or_cancel(
        cancel,
        write_rgb_chunked(&mut stream, rgb_bytes, timeouts.write_chunk),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            drop(stream);
            return SendAttemptResult::UncertainAfterPayload(err.to_string());
        }
        Err(()) => {
            drop(stream);
            return SendAttemptResult::UncertainAfterPayload("打印已取消".to_owned());
        }
    }

    // 4. Read 2nd ACK (30 s timeout), then immediately close TCP 9100.
    let second_ack =
        match run_or_cancel(cancel, read_ack(&mut stream, timeouts.read_ack_after_data)).await {
            Ok(Ok(ack)) => ack,
            Ok(Err(err)) => {
                drop(stream);
                return SendAttemptResult::UncertainAfterPayload(err.to_string());
            }
            Err(()) => {
                drop(stream);
                return SendAttemptResult::UncertainAfterPayload("打印已取消".to_owned());
            }
        };
    drop(stream);

    if second_ack.code.is_ready() {
        SendAttemptResult::PayloadAccepted
    } else {
        SendAttemptResult::UncertainAfterPayload(second_ack.code.label().to_owned())
    }
}

async fn wait_ready_before_next_label(
    address: SocketAddr,
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> WaitResult {
    let deadline = Instant::now() + timeouts.error_recovery_timeout;
    let mut last_seen: Option<Box<Vc500wStatus>> = None;

    loop {
        if is_cancelled(cancel) {
            return Err(("打印已取消".to_owned(), last_seen));
        }
        match run_or_cancel(cancel, fetch_status_unlocked(address, timeouts)).await {
            Err(()) => return Err(("打印已取消".to_owned(), last_seen)),
            Ok(Ok(st)) => {
                let runtime = status::classify_runtime_state(&st);
                if runtime.is_fatal_error() {
                    return Err((runtime.label().to_owned(), Some(Box::new(st))));
                }
                if st.is_ready_to_print() {
                    return Ok(st);
                }
                last_seen = Some(Box::new(st));
            }
            Ok(Err(_)) => {}
        }
        if Instant::now() >= deadline {
            let msg = last_seen
                .as_deref()
                .map(|s| status::classify_runtime_state(s).label().to_owned())
                .unwrap_or_else(|| "等待设备空闲超时".to_owned());
            return Err((msg, last_seen));
        }
        let step = if last_seen
            .as_deref()
            .is_some_and(|s| status::classify_runtime_state(s).is_non_error())
        {
            timeouts.completion_poll
        } else {
            timeouts.error_recovery_poll
        };
        if sleep_or_cancel(step, cancel).await {
            return Err(("打印已取消".to_owned(), last_seen));
        }
    }
}

async fn wait_label_completion(
    address: SocketAddr,
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> WaitResult {
    let mut tracker = Vc500wCompletionTracker::new();
    tracker.mark_data_sent();
    let mut from_error_resolve = false;
    let deadline = Instant::now() + timeouts.completion_timeout;
    let mut last_seen: Option<Box<Vc500wStatus>> = None;

    loop {
        if is_cancelled(cancel) {
            return Err(("打印已取消".to_owned(), last_seen));
        }
        let polled = match run_or_cancel(cancel, fetch_status_unlocked(address, timeouts)).await {
            Err(()) => return Err(("打印已取消".to_owned(), last_seen)),
            Ok(Ok(st)) => st,
            Ok(Err(io_err)) => {
                // Transient disconnect/read failure enters bounded error recovery without resending.
                let recovered = wait_error_recovery(
                    address,
                    &mut tracker,
                    io_err.to_string(),
                    last_seen.clone(),
                    timeouts,
                    cancel,
                )
                .await?;
                from_error_resolve = true;
                recovered
            }
        };

        last_seen = Some(Box::new(polled.clone()));
        match tracker.observe(&polled, from_error_resolve) {
            Vc500wCompletionStep::Completed => return Ok(polled),
            Vc500wCompletionStep::ReturnedToReadyForPrint => {
                // Platform safety tightening: never auto-resend after payload was sent.
                return Err(("设备重置，请核对输出".to_owned(), Some(Box::new(polled))));
            }
            Vc500wCompletionStep::FatalError(runtime) => {
                return Err((runtime.label().to_owned(), Some(Box::new(polled))));
            }
            Vc500wCompletionStep::RecoverableError(runtime) => {
                let recovered = wait_error_recovery(
                    address,
                    &mut tracker,
                    runtime.label().to_owned(),
                    Some(Box::new(polled)),
                    timeouts,
                    cancel,
                )
                .await?;
                from_error_resolve = true;
                last_seen = Some(Box::new(recovered.clone()));
                match tracker.observe(&recovered, true) {
                    Vc500wCompletionStep::Completed => return Ok(recovered),
                    Vc500wCompletionStep::ReturnedToReadyForPrint => {
                        return Err(("设备重置，请核对输出".to_owned(), Some(Box::new(recovered))));
                    }
                    Vc500wCompletionStep::FatalError(rt) => {
                        return Err((rt.label().to_owned(), Some(Box::new(recovered))));
                    }
                    Vc500wCompletionStep::Continue | Vc500wCompletionStep::RecoverableError(_) => {}
                }
            }
            Vc500wCompletionStep::Continue => {}
        }

        if Instant::now() >= deadline {
            return Err(("等待打印完成超时".to_owned(), last_seen));
        }
        if sleep_or_cancel(timeouts.completion_poll, cancel).await {
            return Err(("打印已取消".to_owned(), last_seen));
        }
    }
}

async fn wait_error_recovery(
    address: SocketAddr,
    tracker: &mut Vc500wCompletionTracker,
    initial_error_label: String,
    mut last_seen: Option<Box<Vc500wStatus>>,
    timeouts: Vc500wLinkTimeouts,
    cancel: Option<&Vc500wCancelToken>,
) -> WaitResult {
    let deadline = Instant::now() + timeouts.error_recovery_timeout;
    let mut last_error_label = initial_error_label;

    loop {
        if Instant::now() >= deadline {
            return Err((last_error_label, last_seen));
        }
        if sleep_or_cancel(timeouts.error_recovery_poll, cancel).await {
            return Err(("打印已取消".to_owned(), last_seen));
        }
        match run_or_cancel(cancel, fetch_status_unlocked(address, timeouts)).await {
            Err(()) => return Err(("打印已取消".to_owned(), last_seen)),
            Ok(Ok(st)) => {
                let runtime = tracker.observe_during_recovery(&st);
                last_seen = Some(Box::new(st.clone()));
                if runtime.is_fatal_error() {
                    return Err((runtime.label().to_owned(), Some(Box::new(st))));
                }
                if runtime.is_non_error() {
                    if st.job_stage == Vc500wJobStage::ReadyForPrint {
                        // Platform safety tightening: never auto-resend after payload was sent.
                        return Err(("设备重置，请核对输出".to_owned(), Some(Box::new(st))));
                    }
                    return Ok(st);
                }
                last_error_label = runtime.label().to_owned();
            }
            Ok(Err(_)) => {}
        }
    }
}

/// Validates a `tcp://IP:port` endpoint string without initiating network I/O.
pub fn validate_endpoint(endpoint: &str) -> Result<SocketAddr> {
    let addr = socket_address(endpoint)?;
    ensure!(addr.port() != 0, "端口号不能为 0");
    Ok(addr)
}
