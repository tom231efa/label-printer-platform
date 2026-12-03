//! Periodic, batched, and shutdown-interruptible retention cleanup worker.
use crate::{
    AppState,
    editor_assets::DEFAULT_ORPHAN_GRACE_SECONDS,
    model::now,
    store::{
        DEFAULT_AUDIT_BATCH_SIZE, DEFAULT_EDITOR_ASSET_BATCH_SIZE, DEFAULT_JOB_PAYLOAD_BATCH_SIZE,
        DEFAULT_VARIANT_PAYLOAD_BATCH_SIZE, RetentionStats,
    },
};
use anyhow::Result;
use std::time::Duration;
use tokio::{
    sync::watch,
    time::{MissedTickBehavior, interval, sleep},
};

pub const RETENTION_INITIAL_DELAY: Duration = Duration::from_secs(30);
pub const RETENTION_INTERVAL: Duration = Duration::from_secs(3600);
pub const RETENTION_BATCH_PAUSE: Duration = Duration::from_millis(10);
const SECONDS_PER_DAY: i64 = 86_400;

#[derive(Debug, Clone, Copy)]
pub struct RetentionBatchLimits {
    pub job_payloads: usize,
    pub batch_variants: usize,
    pub audits: usize,
    pub pause: Duration,
}

impl Default for RetentionBatchLimits {
    fn default() -> Self {
        Self {
            job_payloads: DEFAULT_JOB_PAYLOAD_BATCH_SIZE,
            batch_variants: DEFAULT_VARIANT_PAYLOAD_BATCH_SIZE,
            audits: DEFAULT_AUDIT_BATCH_SIZE,
            pause: RETENTION_BATCH_PAUSE,
        }
    }
}

pub(super) async fn monitor_retention(state: &AppState, mut stop: watch::Receiver<bool>) {
    if wait_or_stop(&mut stop, RETENTION_INITIAL_DELAY).await {
        return;
    }
    let mut tick = interval(RETENTION_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            res = stop.changed() => {
                if res.is_err() || *stop.borrow() {
                    break;
                }
            }
        }
        if *stop.borrow() {
            break;
        }
        if let Err(error) = run_retention_pass(state, &mut stop).await {
            eprintln!("retention cleanup error: {error:#}");
        }
    }
}

pub async fn run_retention_pass(
    state: &AppState,
    stop: &mut watch::Receiver<bool>,
) -> Result<RetentionStats> {
    run_retention_pass_with(state, stop, now(), RetentionBatchLimits::default()).await
}

pub async fn run_retention_pass_with(
    state: &AppState,
    stop: &mut watch::Receiver<bool>,
    now_ts: i64,
    limits: RetentionBatchLimits,
) -> Result<RetentionStats> {
    let mut stats = RetentionStats::default();
    if *stop.borrow() {
        stats.interrupted = true;
        return Ok(stats);
    }

    if state.config.job_payload_retention_days > 0 {
        let cutoff = now_ts.saturating_sub(
            i64::from(state.config.job_payload_retention_days).saturating_mul(SECONDS_PER_DAY),
        );
        loop {
            if *stop.borrow() {
                stats.interrupted = true;
                break;
            }
            let store = state.store.clone();
            let batch_limit = limits.job_payloads;
            let pruned = tokio::task::spawn_blocking(move || {
                store.prune_expired_job_payloads_batch(cutoff, now_ts, batch_limit)
            })
            .await??;
            stats.batches_run += 1;
            stats.job_payloads_pruned += pruned;
            if pruned < limits.job_payloads {
                break;
            }
            tokio::task::yield_now().await;
            if wait_or_stop(stop, limits.pause).await {
                stats.interrupted = true;
                break;
            }
        }

        if !stats.interrupted {
            loop {
                if *stop.borrow() {
                    stats.interrupted = true;
                    break;
                }
                let store = state.store.clone();
                let batch_limit = limits.batch_variants;
                let pruned = tokio::task::spawn_blocking(move || {
                    store.prune_expired_batch_variants_batch(cutoff, now_ts, batch_limit)
                })
                .await??;
                stats.batches_run += 1;
                stats.batch_variants_pruned += pruned;
                if pruned < limits.batch_variants {
                    break;
                }
                tokio::task::yield_now().await;
                if wait_or_stop(stop, limits.pause).await {
                    stats.interrupted = true;
                    break;
                }
            }
        }
    }

    if !stats.interrupted && state.config.audit_retention_days > 0 {
        let cutoff = now_ts.saturating_sub(
            i64::from(state.config.audit_retention_days).saturating_mul(SECONDS_PER_DAY),
        );
        loop {
            if *stop.borrow() {
                stats.interrupted = true;
                break;
            }
            let store = state.store.clone();
            let batch_limit = limits.audits;
            let deleted = tokio::task::spawn_blocking(move || {
                store.prune_expired_audits_batch(cutoff, batch_limit)
            })
            .await??;
            stats.batches_run += 1;
            stats.audits_deleted += deleted;
            if deleted < limits.audits {
                break;
            }
            tokio::task::yield_now().await;
            if wait_or_stop(stop, limits.pause).await {
                stats.interrupted = true;
                break;
            }
        }
    }

    if !stats.interrupted {
        let cutoff = now_ts.saturating_sub(DEFAULT_ORPHAN_GRACE_SECONDS);
        loop {
            if *stop.borrow() {
                stats.interrupted = true;
                break;
            }
            let store = state.store.clone();
            let batch_limit = DEFAULT_EDITOR_ASSET_BATCH_SIZE;
            let deleted = tokio::task::spawn_blocking(move || {
                store.prune_orphan_editor_assets_batch(cutoff, batch_limit)
            })
            .await??;
            stats.batches_run += 1;
            stats.editor_assets_deleted += deleted;
            if deleted < batch_limit {
                break;
            }
            tokio::task::yield_now().await;
            if wait_or_stop(stop, limits.pause).await {
                stats.interrupted = true;
                break;
            }
        }
    }

    if stats.any_pruned() {
        let summary = stats.summary();
        let store = state.store.clone();
        let _ = tokio::task::spawn_blocking(move || {
            store.record_audit("retention.pruned", "retention", &summary)
        })
        .await;
    }

    Ok(stats)
}

async fn wait_or_stop(stop: &mut watch::Receiver<bool>, duration: Duration) -> bool {
    if *stop.borrow() {
        return true;
    }
    if duration.is_zero() {
        return *stop.borrow();
    }
    tokio::select! {
        _ = sleep(duration) => *stop.borrow(),
        res = stop.changed() => res.is_err() || *stop.borrow(),
    }
}
