//! Remote IPP job validation and polling for `worker`.
use crate::{
    AppState,
    model::{Job, now},
    polling::observation_key,
    protocol::ipp::Capabilities,
};
use anyhow::{Context, Result, ensure};
use std::time::Duration;
use tokio::{
    sync::watch,
    task::JoinSet,
    time::{MissedTickBehavior, interval},
};

pub(super) fn check_ipp(cap: &Capabilities, job: &Job) -> Result<()> {
    ensure!(cap.operations.contains(&2), "设备不支持 IPP 打印");
    ensure!(cap.operations.contains(&9), "设备不支持 IPP 状态查询");
    ensure!(
        cap.document_formats.contains(&job.document_format),
        "设备不支持该文档格式"
    );
    ensure!(cap.accepting_jobs == Some(true), "设备当前不接收任务");
    ensure!(
        job.copies >= 1 && job.copies <= cap.copies_max,
        "设备不支持所选份数"
    );
    Ok(())
}

pub(super) async fn monitor_remote_jobs(state: &AppState, stop: watch::Receiver<bool>) {
    let mut tick = interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        if *stop.borrow() {
            break;
        }
        if let Ok(jobs) = state.store.pending_remote() {
            let mut pending = JoinSet::new();
            for job in jobs {
                if pending.len() >= 4 {
                    let _ = pending.join_next().await;
                }
                let s = state.clone();
                pending.spawn(async move {
                    if let Err(e) = poll_scheduled(&s, &job).await {
                        eprintln!("job polling error: {e:#}");
                    }
                });
            }
            while pending.join_next().await.is_some() {}
        }
    }
}

enum PollOutcome {
    Observed {
        state: i32,
        reasons: Vec<String>,
        terminal: bool,
    },
    Unavailable,
    Skipped,
}

async fn poll_scheduled(state: &AppState, job: &Job) -> Result<()> {
    let printer = state
        .store
        .printer(&job.printer_id)?
        .context("任务设备不存在")?;
    let Some(permit) = state.polling.begin_remote(
        &printer.config.endpoint,
        &observation_key(&printer),
        &job.id,
    ) else {
        return Ok(());
    };
    match poll_current(state, job).await? {
        PollOutcome::Observed {
            state,
            reasons,
            terminal,
        } => permit.remote(state, &reasons, terminal),
        PollOutcome::Unavailable => permit.complete(false),
        PollOutcome::Skipped => permit.skipped(),
    }
    Ok(())
}

/// A single explicit observation used by integration checks; the background loop uses the
/// adaptive scheduler above. This is not a public HTTP endpoint or a retry loop.
pub async fn poll_one(state: &AppState, job: &Job) -> Result<()> {
    poll_current(state, job).await.map(|_| ())
}

async fn poll_current(state: &AppState, job: &Job) -> Result<PollOutcome> {
    let p = state
        .store
        .printer(&job.printer_id)?
        .context("任务设备不存在")?;
    let gate = state.device_lock(&p.config.endpoint).await;
    let Ok(_hold) = gate.try_lock_owned() else {
        return Ok(PollOutcome::Skipped);
    };
    // Re-read after taking the same lock used for submission/cancel/status requests.
    let Some(job) = state.store.job(&job.id)? else {
        return Ok(PollOutcome::Skipped);
    };
    if !matches!(job.status.as_str(), "submitted" | "cancel_requested") {
        return Ok(PollOutcome::Observed {
            state: 0,
            reasons: vec![],
            terminal: true,
        });
    }
    let current = state
        .store
        .printer(&job.printer_id)?
        .context("任务设备不存在")?;
    ensure!(
        current.config.target_fingerprint() == job.target_fingerprint
            && current.config.endpoint == p.config.endpoint,
        "设备配置已变化，停止查询"
    );
    state.config.endpoint(&p.config.endpoint, "ipp")?;
    let remote = job.remote_job_id.context("缺少设备任务编号")?;
    let result = state.ipp.job_state(&p.config.endpoint, remote).await;
    match result {
        Ok(remote) => {
            let (status, detail) = match remote.state {
                7 => ("canceled", "设备已取消任务".to_owned()),
                8 => ("failed", "设备已终止任务".to_owned()),
                9 if remote
                    .reasons
                    .iter()
                    .any(|r| r == "job-completed-with-errors") =>
                {
                    ("failed", "打印完成但有错误".to_owned())
                }
                9 => ("completed", "已完成".to_owned()),
                3..=6 => {
                    state.store.remote_seen(&job.id, "设备处理中")?;
                    return Ok(PollOutcome::Observed {
                        state: remote.state,
                        reasons: remote.reasons,
                        terminal: false,
                    });
                }
                _ => {
                    eprintln!(
                        "remote job {} reported unknown state: {}",
                        job.id, remote.state
                    );
                    ("needs_review", "未知状态，请现场核对".to_owned())
                }
            };
            state.store.transition(
                &job.id,
                &["submitted", "cancel_requested"],
                status,
                None,
                &detail,
                "job.device_status",
            )?;
            return Ok(PollOutcome::Observed {
                state: remote.state,
                reasons: remote.reasons,
                terminal: true,
            });
        }
        Err(_) if now() - job.updated_at > 300 => {
            state.store.transition(
                &job.id,
                &["submitted", "cancel_requested"],
                "needs_review",
                None,
                "无法获取任务状态，请现场核对",
                "job.status_unavailable",
            )?;
            return Ok(PollOutcome::Observed {
                state: 0,
                reasons: vec![],
                terminal: true,
            });
        }
        Err(_) => {}
    }
    Ok(PollOutcome::Unavailable)
}
