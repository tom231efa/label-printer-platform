//! Configuration, per-device slot locks, and RAII activity guards for [`super::DeviceManager`].

use crate::session::concurrency::ConcurrencyOverrides;
use lp_agent_proto::EpsonEp0Recipient;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::watch;

/// Configurable timing and hardware-tuning options for [`super::DeviceManager`].
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Configurable Epson USB EP0 vendor control recipient (`0xC1` Interface default, `0xC0` Device fallback).
    pub default_ep0_recipient: EpsonEp0Recipient,
    pub default_probe_timeout: Duration,
    pub brother_stale_drain_timeout: Duration,
    pub bt_connect_timeout: Duration,
    pub bt_status_drain_timeout: Duration,
    pub bt_probe_cooldown: Duration,
    pub ble_connect_timeout: Duration,
    pub ble_probe_cooldown: Duration,
    pub ble_scan_duration: Duration,
    pub ble_scan_interval: Duration,
    pub ble_scan_ttl: Duration,
    /// Uses compact GATT protocol timers/pacing for deterministic unit and E2E tests.
    pub ble_fast_protocol: bool,
    pub epson_poll_start_window: Duration,
    pub epson_poll_fast: Duration,
    pub epson_poll_steady: Duration,
    pub epson_poll_max: Duration,
    pub epson_port_poll_interval: Duration,
    pub epson_settings_io_timeout: Duration,
    pub epson_settings_idle_timeout: Duration,
    pub epson_feed_timeout: Duration,
    pub fbpl_poll_start_window: Duration,
    pub fbpl_poll_start: Duration,
    pub fbpl_poll_steady: Duration,
    /// Optional user overrides for agent-side concurrency caps.
    pub concurrency_overrides: ConcurrencyOverrides,
    pub vc500w_poll_interval: Duration,
    pub vc500w_busy_retry_delay: Duration,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            default_ep0_recipient: EpsonEp0Recipient::Interface,
            default_probe_timeout: Duration::from_secs(5),
            brother_stale_drain_timeout: Duration::from_millis(40),
            bt_connect_timeout: Duration::from_secs(8),
            bt_status_drain_timeout: Duration::from_millis(60),
            bt_probe_cooldown: Duration::from_secs(30),
            ble_connect_timeout: Duration::from_secs(10),
            ble_probe_cooldown: Duration::from_secs(30),
            ble_scan_duration: Duration::from_millis(2_500),
            ble_scan_interval: Duration::from_secs(60),
            ble_scan_ttl: Duration::from_secs(180),
            ble_fast_protocol: false,
            epson_poll_start_window: Duration::from_secs(1),
            epson_poll_fast: Duration::from_millis(100),
            epson_poll_steady: Duration::from_millis(500),
            epson_poll_max: Duration::from_secs(2),
            epson_port_poll_interval: Duration::from_millis(50),
            epson_settings_io_timeout: Duration::from_secs(5),
            epson_settings_idle_timeout: Duration::from_secs(10),
            epson_feed_timeout: Duration::from_secs(30),
            fbpl_poll_start_window: Duration::from_secs(2),
            fbpl_poll_start: Duration::from_millis(100),
            fbpl_poll_steady: Duration::from_millis(300),
            concurrency_overrides: ConcurrencyOverrides::default(),
            vc500w_poll_interval: Duration::from_millis(500),
            vc500w_busy_retry_delay: Duration::from_millis(500),
        }
    }
}

impl SessionConfig {
    /// Compact timeouts and poll intervals for deterministic unit/integration tests.
    pub fn fast_for_tests() -> Self {
        Self {
            default_ep0_recipient: EpsonEp0Recipient::Interface,
            default_probe_timeout: Duration::from_millis(250),
            brother_stale_drain_timeout: Duration::from_millis(10),
            bt_connect_timeout: Duration::from_millis(250),
            bt_status_drain_timeout: Duration::from_millis(10),
            bt_probe_cooldown: Duration::from_millis(50),
            ble_connect_timeout: Duration::from_millis(250),
            ble_probe_cooldown: Duration::from_millis(50),
            ble_scan_duration: Duration::from_millis(20),
            ble_scan_interval: Duration::from_millis(100),
            ble_scan_ttl: Duration::from_millis(500),
            ble_fast_protocol: true,
            epson_poll_start_window: Duration::from_millis(20),
            epson_poll_fast: Duration::from_millis(2),
            epson_poll_steady: Duration::from_millis(5),
            epson_poll_max: Duration::from_millis(15),
            epson_port_poll_interval: Duration::from_millis(2),
            epson_settings_io_timeout: Duration::from_millis(250),
            epson_settings_idle_timeout: Duration::from_millis(250),
            epson_feed_timeout: Duration::from_millis(500),
            fbpl_poll_start_window: Duration::from_millis(20),
            fbpl_poll_start: Duration::from_millis(2),
            fbpl_poll_steady: Duration::from_millis(5),
            concurrency_overrides: ConcurrencyOverrides::default(),
            vc500w_poll_interval: Duration::from_millis(5),
            vc500w_busy_retry_delay: Duration::from_millis(5),
        }
    }
}

/// Per-device local concurrency guard and Brother stale-status counter.
pub(crate) struct DeviceSlot {
    pub(crate) busy_printing: AtomicBool,
    pub(crate) lock: tokio::sync::Mutex<()>,
    pub(crate) unanswered_status: AtomicUsize,
}

impl Default for DeviceSlot {
    fn default() -> Self {
        Self {
            busy_printing: AtomicBool::new(false),
            lock: tokio::sync::Mutex::new(()),
            unanswered_status: AtomicUsize::new(0),
        }
    }
}

pub(crate) struct PrintingFlagGuard {
    slot: Arc<DeviceSlot>,
}

impl PrintingFlagGuard {
    pub(crate) fn new(slot: Arc<DeviceSlot>) -> Self {
        slot.busy_printing.store(true, Ordering::Release);
        Self { slot }
    }
}

impl Drop for PrintingFlagGuard {
    fn drop(&mut self) {
        self.slot.busy_printing.store(false, Ordering::Release);
    }
}

pub(crate) struct WriteActivityGuard {
    counter: Arc<watch::Sender<usize>>,
    tracker: Option<Arc<crate::runtime_status::RuntimeStatusTracker>>,
}

impl WriteActivityGuard {
    pub(crate) fn enter(
        counter: Arc<watch::Sender<usize>>,
        tracker: Option<Arc<crate::runtime_status::RuntimeStatusTracker>>,
    ) -> Self {
        let mut next = 0usize;
        counter.send_modify(|n| {
            *n += 1;
            next = *n;
        });
        if let Some(ref tracker) = tracker {
            tracker.sync_active_writes(next);
        }
        Self { counter, tracker }
    }
}

impl Drop for WriteActivityGuard {
    fn drop(&mut self) {
        let mut next = 0usize;
        self.counter.send_modify(|n| {
            *n = n.saturating_sub(1);
            next = *n;
        });
        if let Some(ref tracker) = self.tracker {
            tracker.sync_active_writes(next);
        }
    }
}
