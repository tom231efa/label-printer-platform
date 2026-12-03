//! Independent process-level Wi-Fi Direct uplink monitor.
//!
//! Runs on its own Tokio task completely outside the platform WebSocket session loop so platform
//! disconnects, reconnect backoff sleeps, and slow/stalled USB/Bluetooth/BLE device enumeration
//! can NEVER delay or pause uplink monitoring or permit revocation.

use crate::{
    agent_info,
    wifi::{permit::WifiPermitConfig, pool::WifiConnectionPool},
};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
    time::MissedTickBehavior,
};

/// Handle owning the independent background Wi-Fi Direct uplink monitor task.
///
/// Dropping the guard signals the background task to stop cleanly (and aborts it if needed).
pub struct WifiUplinkMonitor {
    stop_tx: watch::Sender<bool>,
    trigger: Arc<Notify>,
    handle: Option<JoinHandle<()>>,
}

impl WifiUplinkMonitor {
    /// Starts the process-level uplink monitor immediately (before any platform WebSocket
    /// connection is established).
    ///
    /// Configures `pool`'s permit timing from `check_interval` so evidence TTL stays slightly
    /// longer than the monitor cadence, runs an initial permit check immediately, and continues
    /// checking on every tick regardless of platform connectivity, device enumeration, or
    /// process shutdown drain.
    ///
    /// By design this constructor does NOT accept an external shutdown channel: the monitor MUST
    /// stay alive throughout shutdown drain and `shutdown_wifi()` so wired draining jobs do not
    /// suffer permit TTL expiry and wireless transitions during drain still revoke immediately.
    /// The owner stops it via [`Self::stop`] only after drain and Wi-Fi teardown complete.
    pub fn spawn(pool: WifiConnectionPool, check_interval: Duration) -> Self {
        let permit_cfg = WifiPermitConfig::from_check_interval(check_interval);
        pool.set_permit_config(permit_cfg);
        let period = permit_cfg.check_interval;

        let (stop_tx, mut stop_rx) = watch::channel(false);
        let trigger = Arc::new(Notify::new());
        let trigger_bg = Arc::clone(&trigger);

        let handle = tokio::spawn(async move {
            agent_info!(
                "wifi",
                "已启动独立上行监视任务 interval_ms={} ttl_ms={} inspect_timeout_ms={}",
                period.as_millis(),
                permit_cfg.evidence_ttl.as_millis(),
                permit_cfg.inspect_timeout.as_millis()
            );

            // Immediate initial evaluation before platform WS connects.
            if !*stop_rx.borrow() {
                pool.refresh_permit_and_maintain().await;
            }

            let mut interval = tokio::time::interval(period);
            interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
            interval.tick().await; // consume initial immediate tick

            loop {
                tokio::select! {
                    biased;
                    changed = stop_rx.changed() => {
                        if changed.is_err() || *stop_rx.borrow() {
                            break;
                        }
                    }
                    _ = trigger_bg.notified() => {
                        pool.refresh_permit_and_maintain().await;
                    }
                    _ = interval.tick() => {
                        pool.refresh_permit_and_maintain().await;
                    }
                }
            }
        });

        Self {
            stop_tx,
            trigger,
            handle: Some(handle),
        }
    }

    /// Requests an immediate out-of-band permit refresh (for example right after a live platform
    /// WebSocket connection updates `UplinkHint`).
    pub fn trigger_refresh(&self) {
        self.trigger.notify_one();
    }

    /// Gracefully stops the background monitor task and awaits its completion (aborting if a
    /// stalled inspection does not return within the stop grace window).
    pub async fn stop(mut self) {
        let _ = self.stop_tx.send(true);
        if let Some(mut handle) = self.handle.take() {
            tokio::select! {
                _ = &mut handle => {}
                _ = tokio::time::sleep(Duration::from_millis(500)) => {
                    handle.abort();
                }
            }
        }
    }
}

impl Drop for WifiUplinkMonitor {
    fn drop(&mut self) {
        let _ = self.stop_tx.send(true);
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}
