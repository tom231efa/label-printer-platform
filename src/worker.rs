use crate::{
    AppState,
    agent::{
        channel_links, channels,
        concurrency::{AgentBusyError, AgentSlotGuard, LeaseKind, is_agent_busy_error},
        pool_capacity::PoolCapacitySnapshot,
        transport::{acquire_probe_agent_slot, try_claim_agent_print_slot},
    },
    model::{Job, Printer, now},
    polling::{Permit, ProbeDecision, ProbeSource, observation_key},
    protocol::{self, brother, device_state::PrintFailure, epson},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::watch,
    task::{Id, JoinError, JoinSet},
    time::{MissedTickBehavior, interval, timeout},
};

#[path = "worker_monitor.rs"]
mod monitor;
#[path = "worker_probe.rs"]
mod probe;
#[path = "worker_remote.rs"]
mod remote;
#[path = "worker_retention.rs"]
mod retention;
pub use monitor::{
    DEVICE_MONITOR_TICK, monitor_devices, monitor_devices_every, monitor_devices_on_ticks,
};
#[cfg(test)]
use monitor::{MAX_CONCURRENT_PROBES, monitor_devices_with};
pub(crate) use probe::{
    brother_fbpl_observation, brother_ql_observation, brother_ql2_observation,
    brother_status_observation, brother_tdrj_observation, brother_vc500w_observation,
    epson_observation,
};
#[cfg(test)]
pub(crate) use probe::{inspect_brother_template_at, template_mode_eligible};
pub use remote::poll_one;
pub use retention::{RetentionBatchLimits, run_retention_pass, run_retention_pass_with};

pub async fn run(state: AppState, stop: watch::Receiver<bool>) {
    run_with_poll_interval(state, stop, Duration::from_millis(400), None).await;
}

/// Runs the job worker loop with a custom poll interval and optional completed-tick counter
/// (for deterministic integration tests without long fixed sleeps).
#[doc(hidden)]
pub async fn run_with_poll_interval(
    state: AppState,
    stop: watch::Receiver<bool>,
    poll_interval: Duration,
    ticks: Option<Arc<AtomicUsize>>,
) {
    run_with_slot_executor(
        state,
        stop,
        poll_interval,
        ticks,
        |s, job, printer, slot| async move { execute_with_slot(&s, &job, &printer, slot).await },
    )
    .await;
}

#[cfg_attr(not(test), allow(dead_code))]
async fn run_with_executor<F, Fut>(
    state: AppState,
    stop: watch::Receiver<bool>,
    poll_interval: Duration,
    executor: F,
) where
    F: Fn(AppState, Job, Printer) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    let executor = Arc::new(executor);
    run_with_slot_executor(
        state,
        stop,
        poll_interval,
        None,
        move |s, job, printer, _slot| {
            let exec = executor.clone();
            async move { exec(s, job, printer).await }
        },
    )
    .await;
}

async fn run_with_slot_executor<F, Fut>(
    state: AppState,
    mut stop: watch::Receiver<bool>,
    poll_interval: Duration,
    ticks: Option<Arc<AtomicUsize>>,
    executor: F,
) where
    F: Fn(AppState, Job, Printer, Option<AgentSlotGuard>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    let monitor = tokio::spawn(monitor_loop(state.clone(), stop.clone()));
    let executor = Arc::new(executor);
    let mut work = JoinSet::new();
    let mut inflight: HashMap<Id, String> = HashMap::new();
    let mut tick = interval(poll_interval);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        if *stop.borrow() {
            break;
        }
        let slot_woke = state.agents.slot_released_notified();
        tokio::select! {
            _ = tick.tick() => {}
            _ = slot_woke => {}
            Some(result) = work.join_next_with_id(), if !work.is_empty() => {
                handle_worker_exit(&state, &mut inflight, result);
            }
            res = stop.changed() => {
                if res.is_err() || *stop.borrow() {
                    break;
                }
            }
        }
        while let Some(result) = work.try_join_next_with_id() {
            handle_worker_exit(&state, &mut inflight, result);
        }
        if *stop.borrow() {
            break;
        }
        let cap_snap = PoolCapacitySnapshot::capture_all(&state);
        if let Err(e) = state
            .store
            .schedule_dynamic_batches_with_capacity(Some(&cap_snap))
        {
            eprintln!("dynamic batch scheduler error: {e:#}");
        }
        let manual_links = channel_links::list_all_manual_links(&state.store).unwrap_or_default();
        let identities =
            crate::agent::reconcile::list_all_printer_identities(&state.store).unwrap_or_default();
        while work.len() < state.config.workers {
            match state.store.claim_with(|_job, printer| {
                try_claim_agent_print_slot(&state, printer, &manual_links, &identities)
            }) {
                Ok(Some((job, printer, slot_guard))) => {
                    let s = state.clone();
                    let exec = executor.clone();
                    let job_id = job.id.clone();
                    let handle = work.spawn(async move {
                        if let Err(e) = exec(s.clone(), job.clone(), printer, slot_guard).await {
                            eprintln!("worker storage/coordination error: {e:#}");
                            let _ = s.store.transition(
                                &job.id,
                                &["sending"],
                                "needs_review",
                                None,
                                "打印异常中断，请现场核对输出",
                                "job.interrupted",
                            );
                        }
                    });
                    inflight.insert(handle.id(), job_id);
                }
                Ok(None) => break,
                Err(e) => {
                    eprintln!("queue error: {e:#}");
                    break;
                }
            }
        }
        if let Some(counter) = &ticks {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    }
    while let Some(result) = work.join_next_with_id().await {
        handle_worker_exit(&state, &mut inflight, result);
    }
    monitor.abort();
    let _ = monitor.await;
}

fn handle_worker_exit(
    state: &AppState,
    inflight: &mut HashMap<Id, String>,
    result: std::result::Result<(Id, ()), JoinError>,
) {
    match result {
        Ok((task_id, ())) => {
            inflight.remove(&task_id);
        }
        Err(error) => {
            let job_id = inflight.remove(&error.id());
            eprintln!("worker exited unexpectedly: {error}");
            if let Some(job_id) = job_id {
                let (detail, action) = if error.is_panic() {
                    ("打印异常中断，请现场核对输出", "job.worker_panic")
                } else {
                    ("打印异常中断，请现场核对输出", "job.interrupted")
                };
                if let Err(storage_error) = state.store.transition(
                    &job_id,
                    &["sending"],
                    "needs_review",
                    None,
                    detail,
                    action,
                ) {
                    eprintln!(
                        "failed to move panicked job {job_id} to needs_review: {storage_error:#}"
                    );
                }
            }
        }
    }
}

/// Explicit user query. It is never rate limited and also runs while a job awaits review;
/// only a transfer that currently holds the device lock makes it fall back to the cache.
pub async fn probe(state: &AppState, printer: &Printer) -> Result<()> {
    let endpoint = &printer.config.endpoint;
    let fingerprint = observation_key(printer);
    let permit = match state
        .polling
        .begin_probe(endpoint, &fingerprint, ProbeSource::Manual)
    {
        ProbeDecision::Cached => return Ok(()),
        ProbeDecision::Coalesced(mut done) => {
            if !*done.borrow() {
                timeout(Duration::from_secs(35), done.changed())
                    .await
                    .context("正在同步中，请稍候")?
                    .context("同步已完成，请刷新")?;
            }
            return Ok(());
        }
        ProbeDecision::Run(permit) => permit,
    };
    probe_reserved(state, printer, &fingerprint, permit, ProbeSource::Manual).await
}

async fn probe_reserved(
    state: &AppState,
    printer: &Printer,
    fingerprint: &str,
    permit: Permit,
    source: ProbeSource,
) -> Result<()> {
    let gate = state.device_lock(&printer.config.endpoint).await;
    let Ok(_hold) = gate.try_lock_owned() else {
        permit.skipped();
        anyhow::bail!("设备正在打印，暂用上次状态");
    };
    let current = state.store.printer(&printer.id)?.context("设备已删除")?;
    if observation_key(&current) != fingerprint {
        permit.skipped();
        anyhow::bail!("设备配置已变化，请刷新");
    }
    // Background rounds stay quiet while a result is unsettled, or when an active Wi-Fi Direct
    // printer is not currently associated (never switch networks during background polling).
    if source == ProbeSource::Background {
        if state.store.printer_has_unsettled_jobs(&printer.id)? {
            permit.unsettled();
            return Ok(());
        }
        if crate::agent::transport::is_wifi_direct_disconnected(state, &current) {
            permit.skipped();
            return Ok(());
        }
    }
    let _agent_slot = match acquire_probe_agent_slot(state, &current, source).await {
        Ok(guard) => guard,
        Err(AgentBusyError) => {
            permit.deferred_agent_busy();
            return if source == ProbeSource::Background {
                Ok(())
            } else {
                Err(anyhow::Error::new(AgentBusyError))
            };
        }
    };
    let result = if current.config.endpoint.starts_with("agent://") {
        match state.config.printer(&current.config) {
            Ok(()) => {
                crate::agent::transport::probe_printer_for_source(state, &current, source).await
            }
            Err(e) => Err(e),
        }
    } else {
        probe::inspect(state, &current).await
    };
    if let Err(ref e) = result {
        if crate::agent::transport::is_wifi_direct_not_connected_skip(e) {
            permit.skipped();
            return Ok(());
        }
        if crate::agent::transport::is_busy_printing_error(e) {
            permit.skipped();
            anyhow::bail!("{e}");
        }
        if is_agent_busy_error(e) {
            permit.deferred_agent_busy();
            if source == ProbeSource::Background {
                return Ok(());
            }
            return Err(anyhow::Error::new(AgentBusyError));
        }
    }
    let success = result.is_ok();
    let saved = match result {
        Ok((status, cap)) => {
            state
                .store
                .record_poll_observation(&current, &status, Some(cap), None)?
        }
        Err(e) => {
            let short =
                crate::error::log_user_message(&format!("probe failed ({})", current.id), &e);
            state
                .store
                .record_poll_observation(&current, "offline", None, Some(short))?
        }
    };
    if !saved {
        permit.skipped();
        anyhow::bail!("设备配置已变化，请刷新");
    }
    permit.complete(success);
    Ok(())
}

pub async fn execute(state: &AppState, job: &Job, printer: &Printer) -> Result<()> {
    execute_with_slot(state, job, printer, None).await
}

pub(crate) async fn execute_with_slot(
    state: &AppState,
    job: &Job,
    printer: &Printer,
    mut slot_guard: Option<AgentSlotGuard>,
) -> Result<()> {
    let gate = state.device_lock(&printer.config.endpoint).await;
    let _hold = gate.lock_owned().await;
    // Re-read configuration after waiting for a probe. Target edits are blocked by the store.
    let current = state.store.printer(&printer.id)?.context("设备已删除")?;
    if !current.config.enabled {
        state.store.transition(
            &job.id,
            &["sending"],
            "queued",
            None,
            "设备已停用，保持排队",
            "job.paused",
        )?;
        return Ok(());
    }
    if slot_guard.is_none()
        && current.config.endpoint.starts_with("agent://")
        && let Ok(ch) = channels::resolve_channel(state, &current)
    {
        match state.agents.try_acquire_slot(
            &ch.agent_id,
            LeaseKind::PrintJob,
            Some(&current.id),
            &ch.device_key,
            ch.transport,
            ch.adapter_id.as_deref(),
        ) {
            Ok(guard) => slot_guard = guard,
            Err(AgentBusyError) => {
                state.store.transition(
                    &job.id,
                    &["sending"],
                    "queued",
                    None,
                    "代理繁忙，排队等待",
                    "job.paused",
                )?;
                return Ok(());
            }
        }
    }
    let p = &current.config;
    let payload = state.store.job_payload(&job.id)?;
    let mut template_mode = false;
    let mut observed = current.clone();
    let preflight = async {
        state.config.printer(p)?;
        ensure!(
            p.target_fingerprint() == job.target_fingerprint,
            "设备配置已变化，已取消发送"
        );
        let key = observation_key(&current);
        let (status, cap) = match probe::inspect(state, &current).await {
            Ok(reply) => reply,
            Err(error) if is_agent_busy_error(&error) => {
                return Ok(Some("代理繁忙，排队等待".to_owned()));
            }
            Err(error) => {
                let short = crate::error::log_user_message(
                    &format!("preflight probe failed ({})", current.id),
                    &error,
                );
                if state
                    .store
                    .record_poll_observation(&current, "offline", None, Some(short))?
                {
                    state.polling.record_activity(&p.endpoint, &key, false);
                }
                // Nothing was sent. The job keeps its place, like the ones queued behind it, and
                // goes out once a probe sees the device again; `claim` skips offline printers.
                return Ok(Some("设备未应答，保持排队".to_owned()));
            }
        };
        if !state
            .store
            .record_poll_observation(&current, &status, Some(cap.clone()), None)?
        {
            if state
                .store
                .printer(&current.id)?
                .is_some_and(|latest| !latest.config.enabled)
            {
                return Ok(Some("设备已停用，保持排队".to_owned()));
            }
            anyhow::bail!("设备配置已变化，未发送");
        }
        if let Some(latest) = state.store.printer(&current.id)? {
            observed = latest;
        } else {
            observed.capabilities = cap.clone();
            observed.status = status.clone();
            observed.last_seen = Some(now());
            observed.last_error = None;
        }
        state.polling.record_activity(&p.endpoint, &key, true);
        let is_native = crate::models::is_native_adapter(&p.adapter);
        let state_label = cap["device_state"]["label"].as_str().unwrap_or("");
        // Recoverable busy states (printing, feeding, cooling, buffer full) wait in the queue.
        if status == "busy" {
            let reason = if state_label.is_empty() {
                "设备忙碌，排队等待中".to_owned()
            } else {
                format!("设备忙碌（{state_label}），排队等待")
            };
            return Ok(Some(reason));
        }
        // Blocking device errors confirmed before any print data is sent fail cleanly so the
        // operator gets the exact short reason and can retry after fixing the printer.
        if status == "stopped" || (is_native && status == "unknown") {
            let reason = if state_label.is_empty() {
                "设备未就绪"
            } else {
                state_label
            };
            anyhow::bail!("{reason}");
        }
        if p.adapter == "ipp" {
            remote::check_ipp(&serde_json::from_value(cap.clone())?, job)?;
        }
        if is_native {
            ensure!(status == "ready", "设备正在打印其他任务");
            template_mode =
                p.adapter == "brother_raster" && cap["can_switch_mode_for_print"] == true;
            if job.native.is_some() {
                crate::native_api::validate_queued(&observed, job, &payload)?;
            } else {
                if cap["native_print_allowed"] == false && !template_mode {
                    anyhow::bail!("设备或耗材状态不满足打印条件");
                }
                crate::native_dispatch::validate_legacy_native(
                    &observed,
                    &job.document_format,
                    job.copies,
                    &payload,
                )?;
            }
        }
        Ok::<_, anyhow::Error>(None)
    }
    .await;
    match preflight {
        Ok(None) => {}
        Ok(Some(reason)) => {
            state
                .store
                .transition(&job.id, &["sending"], "queued", None, &reason, "job.paused")?;
            return Ok(());
        }
        Err(e) => {
            let short =
                crate::error::log_user_message(&format!("job {} preflight failed", job.id), &e);
            state.store.transition_with_outcome(
                &job.id,
                &["sending"],
                "failed",
                None,
                &format!("发送前校验失败：{short}"),
                "job.preflight_failed",
                Some(0),
                Some(0),
            )?;
            return Ok(());
        }
    }
    let result: Result<(&str, Option<i32>, String)> = if let Some(native) = &job.native {
        async {
            if p.endpoint.starts_with("agent://") {
                crate::agent::transport::print_native_with_slot(
                    state,
                    &observed,
                    job,
                    &payload,
                    &mut slot_guard,
                )
                .await?;
            } else {
                crate::native_api::print_queued(&observed, job, &payload, template_mode).await?;
                if template_mode {
                    verify_template_restore(p, native.output_pages).await?;
                }
            }
            Ok((
                "completed",
                None,
                format!("已完成（{} 张）", native.output_pages),
            ))
        }
        .await
    } else if p.endpoint.starts_with("agent://") {
        crate::agent::transport::print_legacy_with_slot(
            state,
            &observed,
            job,
            &payload,
            &mut slot_guard,
        )
        .await
        .map(|()| ("completed", None, "已完成".into()))
    } else {
        match p.adapter.as_str() {
            "ipp" => state
                .ipp
                .print(
                    &p.endpoint,
                    &job.name,
                    &job.document_format,
                    job.copies,
                    &payload,
                )
                .await
                .map(|r| {
                    if r.job_id.is_some() {
                        ("submitted", r.job_id, "设备已接收，等待打印完成".into())
                    } else {
                        (
                            "needs_review",
                            None,
                            "设备未返回任务编号，请现场核对".into(),
                        )
                    }
                }),
            "raw_tcp" => protocol::raw_send(&p.endpoint, &payload).await.map(|_| {
                (
                    "submitted_unconfirmed",
                    None,
                    "已发送至 RAW 端口，请现场核对".into(),
                )
            }),
            "brother_raster" => {
                async {
                    let options = brother::options::PrintOptions::for_model(&p.model)?;
                    let width = p.media_width_mm.unwrap_or(0);
                    if template_mode {
                        brother::print_job_from_template(&p.endpoint, &[&payload], width, &options)
                            .await?;
                        verify_template_restore(p, 1).await?;
                    } else {
                        brother::print_job(&p.endpoint, &[&payload], width, &options).await?;
                    }
                    Ok(("completed", None, "已完成".into()))
                }
                .await
            }
            "epson_labelworks" => epson::print(
                &p.endpoint,
                &p.model,
                &payload,
                p.media_width_mm.unwrap_or(0),
            )
            .await
            .map(|_| ("completed", None, "已完成".into())),
            _ => unreachable!("validated adapter"),
        }
    };
    match result {
        Ok((status, remote, detail)) => {
            let confirmed = if status == "completed" {
                job.native.as_ref().map(|n| n.output_pages)
            } else {
                None
            };
            state.store.transition_with_confirmed(
                &job.id,
                &["sending"],
                status,
                remote,
                &detail,
                "job.submission",
                confirmed,
            )?;
        }
        Err(e) => {
            if is_agent_busy_error(&e) {
                state.store.transition(
                    &job.id,
                    &["sending"],
                    "queued",
                    None,
                    "代理繁忙，排队等待",
                    "job.paused",
                )?;
                return Ok(());
            }
            if let Some(failure) = PrintFailure::find(&e) {
                match failure {
                    PrintFailure::PreStart {
                        busy,
                        observed: update,
                        ..
                    } => {
                        if let Some(update) = update {
                            let merged =
                                probe::merge_observed_update(&observed.capabilities, update);
                            let _ = state.store.record_poll_observation(
                                &current,
                                &update.status,
                                Some(merged),
                                None,
                            );
                        } else if *busy {
                            // The reservation failed after a ready probe. Wait for another probe
                            // before claiming any queued job for this endpoint.
                            state
                                .store
                                .record_poll_observation(&current, "busy", None, None)?;
                        }
                        if *busy {
                            let short = crate::error::log_user_message(
                                &format!("job {} device busy", job.id),
                                &e,
                            );
                            state.store.transition(
                                &job.id,
                                &["sending"],
                                "queued",
                                None,
                                &format!("设备忙碌（{short}），排队等待"),
                                "job.paused",
                            )?;
                        } else {
                            let short = crate::error::log_user_message(
                                &format!("job {} pre-start failed", job.id),
                                &e,
                            );
                            state.store.transition_with_outcome(
                                &job.id,
                                &["sending"],
                                "failed",
                                None,
                                &format!("发送前校验失败：{short}"),
                                "job.preflight_failed",
                                Some(0),
                                Some(0),
                            )?;
                        }
                        return Ok(());
                    }
                    PrintFailure::Uncertain {
                        confirmed_pages,
                        transmitted_pages,
                        observed: update,
                        ..
                    } => {
                        if let Some(update) = update {
                            let merged =
                                probe::merge_observed_update(&observed.capabilities, update);
                            let _ = state.store.record_poll_observation(
                                &current,
                                &update.status,
                                Some(merged),
                                None,
                            );
                        }
                        let detail = crate::error::log_user_message(
                            &format!("job {} uncertain failure", job.id),
                            &e,
                        );
                        state.store.transition_with_outcome(
                            &job.id,
                            &["sending"],
                            "needs_review",
                            None,
                            &detail,
                            "job.uncertain",
                            Some(*confirmed_pages),
                            *transmitted_pages,
                        )?;
                        return Ok(());
                    }
                }
            }
            let short =
                crate::error::log_user_message(&format!("job {} submission uncertain", job.id), &e);
            state.store.transition(
                &job.id,
                &["sending"],
                "needs_review",
                None,
                &format!("打印结果未确认，请现场核对：{short}"),
                "job.uncertain",
            )?;
        }
    }
    Ok(())
}

async fn verify_template_restore(p: &crate::model::PrinterInput, pages: usize) -> Result<()> {
    match protocol::web_status::brother(&p.endpoint, p.web_url.as_deref(), &p.model).await {
        Ok(value) if value["command_mode"] == "P-touch Template" => Ok(()),
        _ => Err(
            PrintFailure::uncertain("打印完成，设备模式待核对", pages, pages)
                .with_transmitted(pages)
                .into(),
        ),
    }
}

async fn monitor_loop(state: AppState, stop: watch::Receiver<bool>) {
    tokio::join!(
        remote::monitor_remote_jobs(&state, stop.clone()),
        monitor_devices(&state, stop.clone()),
        retention::monitor_retention(&state, stop)
    );
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
