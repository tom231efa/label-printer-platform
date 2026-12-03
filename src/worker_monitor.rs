//! Background device monitoring loop with bounded probe concurrency and injectable ticks for tests.
use crate::{
    AppState,
    model::Printer,
    polling::{Permit, ProbeDecision, ProbeSource, observation_key},
};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::{MissedTickBehavior, interval},
};

pub const DEVICE_MONITOR_TICK: Duration = Duration::from_secs(1);
pub(super) const MAX_CONCURRENT_PROBES: usize = 4;

pub async fn monitor_devices(state: &AppState, stop: watch::Receiver<bool>) {
    monitor_devices_every(state, stop, DEVICE_MONITOR_TICK).await;
}

/// Drives the background device monitor with a custom tick interval (for fast tests).
#[doc(hidden)]
pub async fn monitor_devices_every(
    state: &AppState,
    stop: watch::Receiver<bool>,
    tick_interval: Duration,
) {
    monitor_devices_with(state, stop, tick_interval, |s, p, key, permit| async move {
        let _ = super::probe_reserved(&s, &p, &key, permit, ProbeSource::Background).await;
    })
    .await;
}

/// Drives the background device monitor from an explicit tick channel for deterministic tests.
/// Each tick replies on the provided oneshot once the scan pass finishes (after spawning any due
/// probes), eliminating fixed-sleep races against wall-clock ticks.
#[doc(hidden)]
pub async fn monitor_devices_on_ticks(
    state: &AppState,
    mut stop: watch::Receiver<bool>,
    mut ticks: mpsc::Receiver<oneshot::Sender<()>>,
) {
    let probe_fn = Arc::new(
        |s: AppState, p: Printer, key: String, permit: Permit| async move {
            let _ = super::probe_reserved(&s, &p, &key, permit, ProbeSource::Background).await;
        },
    );
    let mut checks = JoinSet::new();
    loop {
        if *stop.borrow() {
            break;
        }
        let mut ack = None;
        tokio::select! {
            maybe_ack = ticks.recv() => {
                let Some(tx) = maybe_ack else {
                    break;
                };
                ack = Some(tx);
            }
            Some(_) = checks.join_next(), if !checks.is_empty() => {}
            res = stop.changed() => {
                if res.is_err() || *stop.borrow() {
                    break;
                }
            }
        }
        while checks.try_join_next().is_some() {}
        if *stop.borrow() {
            break;
        }
        spawn_due_probes(state, &mut checks, &probe_fn);
        if let Some(tx) = ack {
            let _ = tx.send(());
        }
    }
    checks.abort_all();
    while checks.join_next().await.is_some() {}
}

pub(super) async fn monitor_devices_with<F, Fut>(
    state: &AppState,
    mut stop: watch::Receiver<bool>,
    tick_interval: Duration,
    probe_fn: F,
) where
    F: Fn(AppState, Printer, String, Permit) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    // Inventory is local; reserve only *due* endpoints before launching tasks or
    // querying per-printer jobs. Keeping `checks` across ticks avoids letting a slow
    // or offline printer delay other due printers past the 1 s tick.
    let probe_fn = Arc::new(probe_fn);
    let mut checks = JoinSet::new();
    let mut tick = interval(tick_interval);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        if *stop.borrow() {
            break;
        }
        tokio::select! {
            _ = tick.tick() => {}
            Some(_) = checks.join_next(), if !checks.is_empty() => {}
            res = stop.changed() => {
                if res.is_err() || *stop.borrow() {
                    break;
                }
            }
        }
        while checks.try_join_next().is_some() {}
        if *stop.borrow() {
            break;
        }
        spawn_due_probes(state, &mut checks, &probe_fn);
    }
    checks.abort_all();
    while checks.join_next().await.is_some() {}
}

fn spawn_due_probes<F, Fut>(state: &AppState, checks: &mut JoinSet<()>, probe_fn: &Arc<F>)
where
    F: Fn(AppState, Printer, String, Permit) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    if checks.len() >= MAX_CONCURRENT_PROBES {
        return;
    }
    if let Ok(printers) = state.store.printers() {
        for p in printers.into_iter().filter(|p| p.config.enabled) {
            if checks.len() >= MAX_CONCURRENT_PROBES {
                break;
            }
            if crate::agent::transport::should_skip_background_poll(state, &p) {
                continue;
            }
            let key = observation_key(&p);
            let ProbeDecision::Run(permit) =
                state
                    .polling
                    .begin_probe(&p.config.endpoint, &key, ProbeSource::Background)
            else {
                continue;
            };
            let s = state.clone();
            let run_probe = probe_fn.clone();
            checks.spawn(async move {
                run_probe(s, p, key, permit).await;
            });
        }
    }
}
