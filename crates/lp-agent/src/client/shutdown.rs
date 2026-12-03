//! Unified single-deadline shutdown & drain coordinator for [`crate::client::PlatformClient`].
//!
//! Structural invariants:
//! 1. Every shutdown exit (pre-connect, policy check, WS dial, handshake, active session loop,
//!    reconnect backoff, remote uninstall) drains in-flight hardware writes BEFORE shutting down
//!    Wi-Fi Direct links or exiting.
//! 2. One [`ShutdownBudget`] deadline governs BOTH waiting for active hardware writes AND flushing
//!    outbound WebSocket frames (`JobProgress`, `JobResult`, `Close`) so a stalled TCP/WS peer can
//!    never stretch shutdown past the configured timeout.

use crate::{
    agent_info, agent_warn,
    client::{wifi_bg::WifiBackgroundController, ws_helpers::send_envelope},
    session::DeviceManager,
    state::unix_now,
    wifi::WifiCleanupStatus,
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{Envelope, MessageBody, messages::AgentUninstallResult};
use std::{
    future::Future,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

/// Races `fut` against a `shutdown` signal; returns `None` immediately when shutdown is requested
/// (dropping/abandoning `fut`, e.g. a stalled Bluetooth/BLE enumeration or blocked WS send).
pub(super) async fn run_or_shutdown<F: Future>(
    shutdown: &mut watch::Receiver<bool>,
    fut: F,
) -> Option<F::Output> {
    if *shutdown.borrow() {
        return None;
    }
    tokio::pin!(fut);
    let mut watch_closed = false;
    loop {
        tokio::select! {
            biased;
            res = shutdown.changed(), if !watch_closed => {
                match res {
                    Ok(()) if *shutdown.borrow() => return None,
                    Ok(()) => {}
                    Err(_) => watch_closed = true,
                }
            }
            out = &mut fut => return Some(out),
        }
    }
}

/// Single shared deadline governing an entire shutdown drain (active-write wait + WS flush + close).
#[derive(Debug, Clone, Copy)]
pub(super) struct ShutdownBudget {
    deadline: Instant,
    total: Duration,
}

impl ShutdownBudget {
    pub(super) fn new(timeout: Duration) -> Self {
        Self {
            deadline: Instant::now() + timeout,
            total: timeout,
        }
    }

    pub(super) fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    pub(super) fn is_expired(&self) -> bool {
        self.remaining().is_zero()
    }

    pub(super) fn total(&self) -> Duration {
        self.total
    }
}

/// Result of draining hardware writes and running Wi-Fi Direct teardown within one
/// [`ShutdownBudget`], carrying the exact three-state [`WifiCleanupStatus`] so callers never
/// misreport `PendingCleanup` or `Failed` as clean completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShutdownOutcome {
    pub(super) drained: bool,
    pub(super) wifi_cleanup: WifiCleanupStatus,
}

fn log_shutdown_wifi_cleanup(stage: &str, status: &WifiCleanupStatus) {
    match status {
        WifiCleanupStatus::Cleaned => {}
        WifiCleanupStatus::PendingCleanup { reason } => {
            agent_warn!(
                "client",
                "停机无线清理未完成，已保留待清理 stage={stage} status=pending_cleanup reason={reason}"
            );
        }
        WifiCleanupStatus::Failed { reason } => {
            agent_warn!(
                "client",
                "停机无线清理失败 stage={stage} status=failed reason={reason}"
            );
        }
    }
}

/// Drains in-flight hardware writes and tears down managed Wi-Fi Direct links when no active
/// WebSocket sink is available (e.g. shutdown during policy check, WS connect, handshake, or
/// reconnect backoff).
pub(super) async fn drain_without_ws(
    manager: &DeviceManager,
    stopping: &AtomicBool,
    budget: &ShutdownBudget,
    stage: &str,
) -> ShutdownOutcome {
    stopping.store(true, Ordering::Release);
    let in_flight = manager.active_write_count();
    if in_flight > 0 {
        agent_info!(
            "client",
            "收到停止信号（stage={stage}），等待在途打印写入完成 active_writes={in_flight} drain_timeout_secs={}",
            budget.total().as_secs()
        );
    }
    let drained = manager.wait_for_active_writes(budget.remaining()).await;
    if in_flight > 0 {
        agent_info!(
            "client",
            "停止前在途打印等待结束 stage={stage} drained={drained}"
        );
    }
    let wifi_cleanup = manager.shutdown_wifi().await;
    log_shutdown_wifi_cleanup(stage, &wifi_cleanup);
    ShutdownOutcome {
        drained,
        wifi_cleanup,
    }
}

/// Drains in-flight print writes AND flushes queued outbound envelopes (`JobProgress`, `JobResult`)
/// onto `ws_sink` under ONE shared [`ShutdownBudget`] deadline.
///
/// If `ws_sink` stalls or fails, outbound flushing stops immediately once `budget` expires (or on
/// send error) without blocking active hardware writes or extending total shutdown past `budget`.
pub(super) async fn drain_active_writes_and_flush_with_budget<S>(
    manager: &DeviceManager,
    budget: &ShutdownBudget,
    out_rx: &mut mpsc::UnboundedReceiver<Envelope>,
    ws_sink: &mut S,
) -> bool
where
    S: SinkExt<Message, Error = WsError> + Unpin,
{
    let had_active = manager.active_write_count() > 0;
    let mut sink_alive = true;

    let drained = {
        let drain_fut = manager.wait_for_active_writes(budget.remaining());
        tokio::pin!(drain_fut);
        loop {
            tokio::select! {
                done = &mut drain_fut => break done,
                maybe_env = out_rx.recv(), if sink_alive => {
                    match maybe_env {
                        Some(env) => {
                            let rem = budget.remaining();
                            if rem.is_zero() {
                                sink_alive = false;
                            } else {
                                match tokio::time::timeout(rem, send_envelope(ws_sink, &env)).await {
                                    Ok(Ok(())) => {}
                                    Ok(Err(_)) | Err(_) => {
                                        sink_alive = false;
                                    }
                                }
                            }
                        }
                        None => {
                            sink_alive = false;
                        }
                    }
                }
            }
        }
    };

    if had_active && drained && sink_alive && !budget.is_expired() {
        // Give the just-finished job task a short bounded slice (strictly inside `budget`)
        // to enqueue its final `JobResult`.
        let grace_deadline = (Instant::now() + Duration::from_millis(250)).min(budget.deadline);
        loop {
            let step_rem = Duration::from_millis(80)
                .min(grace_deadline.saturating_duration_since(Instant::now()));
            if step_rem.is_zero() {
                break;
            }
            match tokio::time::timeout(step_rem, out_rx.recv()).await {
                Ok(Some(env)) => {
                    let is_result = matches!(env.payload, MessageBody::JobResult(_));
                    let send_rem = budget.remaining();
                    if send_rem.is_zero()
                        || !matches!(
                            tokio::time::timeout(send_rem, send_envelope(ws_sink, &env)).await,
                            Ok(Ok(()))
                        )
                    {
                        sink_alive = false;
                        break;
                    }
                    if is_result {
                        break;
                    }
                }
                Ok(None) | Err(_) => break,
            }
        }
    }

    while sink_alive && !budget.is_expired() {
        let Ok(env) = out_rx.try_recv() else {
            break;
        };
        let send_rem = budget.remaining();
        if send_rem.is_zero()
            || !matches!(
                tokio::time::timeout(send_rem, send_envelope(ws_sink, &env)).await,
                Ok(Ok(()))
            )
        {
            sink_alive = false;
            break;
        }
    }

    if sink_alive && !budget.is_expired() {
        let close_rem = Duration::from_millis(500).min(budget.remaining());
        let _ = tokio::time::timeout(close_rem, async {
            let _ = ws_sink.send(Message::Close(None)).await;
            let _ = ws_sink.close().await;
        })
        .await;
    }

    drained
}

/// Runs unified active-session shutdown under ONE [`ShutdownBudget`]:
/// 1. Marks `stopping = true` so new print dispatches are refused immediately.
/// 2. Cancels any background Wi-Fi scan/verify task (bounded by `budget.remaining()`).
/// 3. Drains active hardware writes + flushes queued WS frames + sends Close under `budget`.
/// 4. Tears down managed Wi-Fi Direct links (`shutdown_wifi`) strictly BEFORE returning so the
///    outer loop stops `WifiUplinkMonitor` last.
pub(super) async fn finish_ws_shutdown<S>(
    manager: &DeviceManager,
    stopping: &AtomicBool,
    bg_wifi: Option<&mut WifiBackgroundController>,
    out_rx: &mut mpsc::UnboundedReceiver<Envelope>,
    ws_sink: &mut S,
    budget: &ShutdownBudget,
    stage: &str,
) -> ShutdownOutcome
where
    S: SinkExt<Message, Error = WsError> + Unpin,
{
    stopping.store(true, Ordering::Release);
    if let Some(bg) = bg_wifi {
        let _ = tokio::time::timeout(budget.remaining(), bg.cancel_all()).await;
    }
    let in_flight = manager.active_write_count();
    if in_flight > 0 {
        agent_info!(
            "client",
            "收到停止信号（stage={stage}），等待在途打印写入完成 active_writes={in_flight} drain_timeout_secs={}",
            budget.total().as_secs()
        );
    }
    let drained = drain_active_writes_and_flush_with_budget(manager, budget, out_rx, ws_sink).await;
    if in_flight > 0 {
        agent_info!(
            "client",
            "停止前在途打印等待结束 stage={stage} drained={drained}"
        );
    }
    let wifi_cleanup = manager.shutdown_wifi().await;
    log_shutdown_wifi_cleanup(stage, &wifi_cleanup);
    ShutdownOutcome {
        drained,
        wifi_cleanup,
    }
}

/// Handles `agent.uninstall` acceptance under ONE single [`ShutdownBudget`] covering ack send,
/// WS close handshake, background Wi-Fi cancellation, active hardware-write draining, and final
/// `shutdown_wifi()`.
#[allow(clippy::too_many_arguments)]
pub(super) async fn finish_ws_uninstall<S, R>(
    manager: &DeviceManager,
    uninstalling: &AtomicBool,
    stopping: &AtomicBool,
    bg_wifi: &mut WifiBackgroundController,
    ws_sink: &mut S,
    ws_rx: &mut R,
    req_id: Option<String>,
    budget: &ShutdownBudget,
) -> ShutdownOutcome
where
    S: SinkExt<Message, Error = WsError> + Unpin,
    R: futures_util::Stream<Item = Result<Message, WsError>> + Unpin,
{
    uninstalling.store(true, Ordering::Release);
    stopping.store(true, Ordering::Release);
    let ack = Envelope::new(
        req_id,
        unix_now(),
        MessageBody::AgentUninstallResult(AgentUninstallResult {
            accepted: true,
            error_code: None,
            error_message: None,
        }),
    );
    let _ = tokio::time::timeout(budget.remaining(), send_envelope(ws_sink, &ack)).await;
    let close_rem = Duration::from_millis(200).min(budget.remaining());
    let _ = tokio::time::timeout(close_rem, async {
        let _ = ws_sink.send(Message::Close(None)).await;
        let _ = ws_sink.close().await;
    })
    .await;
    let peer_rem = Duration::from_millis(500).min(budget.remaining());
    let _ = tokio::time::timeout(peer_rem, async {
        while let Some(Ok(frame)) = ws_rx.next().await {
            if matches!(frame, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
    let _ = tokio::time::timeout(budget.remaining(), bg_wifi.cancel_all()).await;
    let drained = manager.wait_for_active_writes(budget.remaining()).await;
    let wifi_cleanup = manager.shutdown_wifi().await;
    log_shutdown_wifi_cleanup("ws_uninstall", &wifi_cleanup);
    ShutdownOutcome {
        drained,
        wifi_cleanup,
    }
}

/// Convenience wrapper allocating a fresh [`ShutdownBudget`] for `timeout`.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) async fn drain_active_writes_and_flush<S>(
    manager: &DeviceManager,
    timeout: Duration,
    out_rx: &mut mpsc::UnboundedReceiver<Envelope>,
    ws_sink: &mut S,
) -> bool
where
    S: SinkExt<Message, Error = WsError> + Unpin,
{
    let budget = ShutdownBudget::new(timeout);
    drain_active_writes_and_flush_with_budget(manager, &budget, out_rx, ws_sink).await
}
