//! Per-endpoint read-only request scheduling. Durations are platform policy, not vendor limits.
use crate::model::{Printer, digest_hex};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::watch, time::Instant};

pub const BACKGROUND_POLL_INTERVAL: Duration = Duration::from_secs(15);
const FIRST_PROBE_STAGGER_MAX_MS: u64 = 5_000;

pub(crate) fn observation_key(printer: &Printer) -> String {
    let p = &printer.config;
    let fields = serde_json::json!([
        printer.id,
        p.endpoint,
        p.adapter,
        p.model,
        p.media_width_mm,
        p.web_url,
        p.enabled
    ]);
    digest_hex(fields.to_string().as_bytes())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeSource {
    Manual,
    Background,
}

pub enum ProbeDecision {
    Run(Permit),
    Coalesced(watch::Receiver<bool>),
    Cached,
}

#[derive(Default)]
pub struct Polling {
    registry: Mutex<Registry>,
}

#[derive(Default)]
struct Registry {
    entries: HashMap<String, Entry>,
    serial: u64,
    time_offset: Duration,
    frozen_at: Option<Instant>,
}

struct Entry {
    fingerprint: String,
    next_background: Instant,
    last_attempt: Option<Instant>,
    last_success: Option<Instant>,
    failures: u32,
    flight: Option<Flight>,
    remote: Option<Remote>,
    reason: &'static str,
}

struct Flight {
    serial: u64,
    kind: Kind,
    done: watch::Sender<bool>,
}
#[derive(Clone)]
enum Kind {
    Probe,
    Remote(String),
}
struct Remote {
    id: String,
    due: Instant,
    failures: u32,
    stable: u32,
    marker: Option<u64>,
}

/// Dropping an interrupted request wakes coalesced callers and schedules the next 15 s retry.
pub struct Permit {
    owner: Arc<Polling>,
    endpoint: String,
    serial: u64,
    finished: bool,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub idle_interval_seconds: u64,
    pub idle_max_interval_seconds: u64,
    pub next_background_in_seconds: Option<u64>,
    pub next_job_poll_in_seconds: Option<u64>,
    pub last_probe_age_seconds: Option<u64>,
    pub last_success_age_seconds: Option<u64>,
    pub consecutive_failures: u32,
    pub in_flight: bool,
    pub reason: &'static str,
}

fn fingerprint_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |value, byte| {
        (value ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}
fn jitter(endpoint: &str, base: Duration, maximum: Duration) -> Duration {
    // Stable across processes/restarts, positive-only 0..20%, capped after applying jitter.
    let millis = base.as_millis() as u64;
    Duration::from_millis(millis + fingerprint_hash(endpoint) % (millis / 5 + 1)).min(maximum)
}
fn backoff(base: Duration, count: u32, cap: Duration) -> Duration {
    base.saturating_mul(1_u32 << count.saturating_sub(1).min(16))
        .min(cap)
}
fn remaining(deadline: Instant, now: Instant) -> u64 {
    deadline
        .saturating_duration_since(now)
        .as_millis()
        .div_ceil(1000) as u64
}

impl Entry {
    fn new(endpoint: &str, fingerprint: &str, now: Instant) -> Self {
        Self {
            fingerprint: fingerprint.into(),
            // Spread initial probes over a small window without delaying manual refreshes.
            next_background: now
                + Duration::from_millis(
                    fingerprint_hash(endpoint) % (FIRST_PROBE_STAGGER_MAX_MS + 1),
                ),
            last_attempt: None,
            last_success: None,
            failures: 0,
            flight: None,
            remote: None,
            reason: "startup_jitter",
        }
    }

    fn observed(&mut self, now: Instant, success: bool) {
        self.last_attempt = Some(now);
        self.next_background = now + BACKGROUND_POLL_INTERVAL;
        if success {
            self.last_success = Some(now);
            self.failures = 0;
            self.reason = "healthy_cache";
        } else {
            self.failures = self.failures.saturating_add(1);
            self.reason = "offline_retry";
        }
    }
}

impl Registry {
    fn now(&self) -> Instant {
        self.frozen_at.unwrap_or_else(Instant::now) + self.time_offset
    }

    fn entry(&mut self, endpoint: &str, fingerprint: &str, now: Instant) -> &mut Entry {
        // Keep churn from deleted/edited endpoints bounded; never evict an active request.
        if !self.entries.contains_key(endpoint) && self.entries.len() >= 4096 {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, e)| e.flight.is_none())
                .min_by_key(|(_, e)| e.last_attempt.unwrap_or(e.next_background))
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.entries.remove(&oldest);
            }
        }
        let entry = self
            .entries
            .entry(endpoint.into())
            .or_insert_with(|| Entry::new(endpoint, fingerprint, now));
        if entry.fingerprint != fingerprint && entry.flight.is_none() {
            *entry = Entry::new(endpoint, fingerprint, now);
        }
        entry
    }
}

impl Polling {
    /// Freezes this scheduler's clock at the current instant so virtual-time tests never drift
    /// with wall-clock time while real I/O runs. Production never calls this.
    #[doc(hidden)]
    pub fn pause_clock(&self) {
        let mut registry = self.registry.lock().expect("poll registry lock");
        let current = registry.now();
        registry.frozen_at = Some(current);
        registry.time_offset = Duration::ZERO;
    }

    /// Advances this scheduler's clock for fast virtual-time testing without sleeping.
    #[doc(hidden)]
    pub fn advance_clock(&self, delta: Duration) {
        let mut registry = self.registry.lock().expect("poll registry lock");
        registry.time_offset += delta;
    }

    pub fn begin_probe(
        self: &Arc<Self>,
        endpoint: &str,
        fingerprint: &str,
        source: ProbeSource,
    ) -> ProbeDecision {
        self.begin_probe_inner(endpoint, fingerprint, source, None)
    }
    #[cfg(test)]
    fn begin_probe_at(
        self: &Arc<Self>,
        endpoint: &str,
        fingerprint: &str,
        source: ProbeSource,
        now: Instant,
    ) -> ProbeDecision {
        self.begin_probe_inner(endpoint, fingerprint, source, Some(now))
    }
    fn begin_probe_inner(
        self: &Arc<Self>,
        endpoint: &str,
        fingerprint: &str,
        source: ProbeSource,
        override_now: Option<Instant>,
    ) -> ProbeDecision {
        let mut registry = self.registry.lock().expect("poll registry lock");
        let now = override_now.unwrap_or_else(|| registry.now());
        registry.serial = registry.serial.wrapping_add(1);
        let serial = registry.serial;
        let entry = registry.entry(endpoint, fingerprint, now);
        if let Some(flight) = &entry.flight {
            return if matches!(flight.kind, Kind::Probe) && entry.fingerprint == fingerprint {
                ProbeDecision::Coalesced(flight.done.subscribe())
            } else {
                ProbeDecision::Cached
            };
        }
        // An explicit user query is never rate limited; only background rounds are paced.
        if source == ProbeSource::Background && now < entry.next_background {
            return ProbeDecision::Cached;
        }
        let (done, _) = watch::channel(false);
        entry.flight = Some(Flight {
            serial,
            kind: Kind::Probe,
            done,
        });
        entry.last_attempt = Some(now);
        entry.reason = "query_in_flight";
        ProbeDecision::Run(Permit {
            owner: self.clone(),
            endpoint: endpoint.into(),
            serial,
            finished: false,
        })
    }

    pub fn begin_remote(
        self: &Arc<Self>,
        endpoint: &str,
        fingerprint: &str,
        job: &str,
    ) -> Option<Permit> {
        self.begin_remote_inner(endpoint, fingerprint, job, None)
    }
    #[cfg(test)]
    fn begin_remote_at(
        self: &Arc<Self>,
        endpoint: &str,
        fingerprint: &str,
        job: &str,
        now: Instant,
    ) -> Option<Permit> {
        self.begin_remote_inner(endpoint, fingerprint, job, Some(now))
    }
    fn begin_remote_inner(
        self: &Arc<Self>,
        endpoint: &str,
        fingerprint: &str,
        job: &str,
        override_now: Option<Instant>,
    ) -> Option<Permit> {
        let mut registry = self.registry.lock().expect("poll registry lock");
        let now = override_now.unwrap_or_else(|| registry.now());
        registry.serial = registry.serial.wrapping_add(1);
        let serial = registry.serial;
        let entry = registry.entry(endpoint, fingerprint, now);
        if entry.flight.is_some() {
            return None;
        }
        let remote = entry.remote.get_or_insert_with(|| Remote {
            id: job.into(),
            due: now,
            failures: 0,
            stable: 0,
            marker: None,
        });
        if remote.id != job {
            *remote = Remote {
                id: job.into(),
                due: now,
                failures: 0,
                stable: 0,
                marker: None,
            };
        }
        if now < remote.due {
            return None;
        }
        let (done, _) = watch::channel(false);
        entry.flight = Some(Flight {
            serial,
            kind: Kind::Remote(job.into()),
            done,
        });
        entry.reason = "job_query_in_flight";
        Some(Permit {
            owner: self.clone(),
            endpoint: endpoint.into(),
            serial,
            finished: false,
        })
    }

    /// Print/preflight already read the printer under the endpoint lock: avoid a redundant idle read.
    pub fn record_activity(&self, endpoint: &str, fingerprint: &str, success: bool) {
        let mut registry = self.registry.lock().expect("poll registry lock");
        let now = registry.now();
        let entry = registry.entry(endpoint, fingerprint, now);
        if entry.fingerprint != fingerprint {
            return;
        }
        entry.observed(now, success);
        if success {
            entry.reason = "print_activity_cooldown";
        }
    }

    pub fn snapshot(&self, endpoint: &str) -> Snapshot {
        self.snapshot_matching(endpoint, None)
    }

    /// Removes a stale polling entry when an endpoint is absorbed or retired and idle.
    pub fn remove(&self, endpoint: &str) {
        let mut registry = self.registry.lock().expect("poll registry lock");
        if registry
            .entries
            .get(endpoint)
            .is_some_and(|entry| entry.flight.is_none())
        {
            registry.entries.remove(endpoint);
        }
    }

    pub fn snapshot_for(&self, printer: &Printer) -> Snapshot {
        self.snapshot_matching(&printer.config.endpoint, Some(&observation_key(printer)))
    }

    fn snapshot_matching(&self, endpoint: &str, key: Option<&str>) -> Snapshot {
        let registry = self.registry.lock().expect("poll registry lock");
        let now = registry.now();
        let entry = registry
            .entries
            .get(endpoint)
            .filter(|e| key.is_none_or(|expected| e.fingerprint == expected));
        Snapshot {
            idle_interval_seconds: BACKGROUND_POLL_INTERVAL.as_secs(),
            idle_max_interval_seconds: BACKGROUND_POLL_INTERVAL.as_secs(),
            next_background_in_seconds: entry.map(|e| remaining(e.next_background, now)),
            next_job_poll_in_seconds: entry
                .and_then(|e| e.remote.as_ref())
                .map(|r| remaining(r.due, now)),
            last_probe_age_seconds: entry
                .and_then(|e| e.last_attempt)
                .map(|t| now.saturating_duration_since(t).as_secs()),
            last_success_age_seconds: entry
                .and_then(|e| e.last_success)
                .map(|t| now.saturating_duration_since(t).as_secs()),
            consecutive_failures: entry.map_or(0, |e| e.failures),
            in_flight: entry.is_some_and(|e| e.flight.is_some()),
            reason: entry.map_or("not_yet_observed", |e| e.reason),
        }
    }

    fn finish_now(&self, endpoint: &str, serial: u64, outcome: Outcome) {
        self.finish_inner(endpoint, serial, outcome, None);
    }

    #[cfg(test)]
    fn finish(&self, endpoint: &str, serial: u64, outcome: Outcome, now: Instant) {
        self.finish_inner(endpoint, serial, outcome, Some(now));
    }

    fn finish_inner(
        &self,
        endpoint: &str,
        serial: u64,
        outcome: Outcome,
        override_now: Option<Instant>,
    ) {
        let mut registry = self.registry.lock().expect("poll registry lock");
        let now = override_now.unwrap_or_else(|| registry.now());
        let Some(entry) = registry.entries.get_mut(endpoint) else {
            return;
        };
        if !entry.flight.as_ref().is_some_and(|f| f.serial == serial) {
            return;
        }
        let flight = entry.flight.take().expect("matching flight");
        match (&flight.kind, outcome) {
            (_, Outcome::Skipped(reason)) => {
                entry.next_background = now + BACKGROUND_POLL_INTERVAL;
                if let Some(remote) = &mut entry.remote {
                    remote.due = now + Duration::from_secs(2);
                }
                entry.reason = reason;
            }
            (Kind::Probe, outcome) => entry.observed(now, matches!(outcome, Outcome::Success)),
            (Kind::Remote(id), Outcome::Remote { marker, terminal }) => {
                if terminal {
                    entry.remote = None;
                } else if let Some(remote) = &mut entry.remote
                    && remote.id == *id
                {
                    remote.stable = if remote.marker == Some(marker) {
                        remote.stable.saturating_add(1)
                    } else {
                        0
                    };
                    remote.marker = Some(marker);
                    remote.failures = 0;
                    let base = Duration::from_secs(2).saturating_mul(1_u32 << remote.stable.min(4));
                    remote.due = now
                        + jitter(
                            endpoint,
                            base.min(Duration::from_secs(15)),
                            Duration::from_secs(15),
                        );
                }
                entry.next_background = now + BACKGROUND_POLL_INTERVAL;
                entry.reason = if terminal {
                    "job_terminal_cooldown"
                } else {
                    "job_status_backoff"
                };
            }
            (Kind::Remote(_), _) => {
                if let Some(remote) = &mut entry.remote {
                    remote.failures = remote.failures.saturating_add(1);
                    remote.due = now
                        + jitter(
                            endpoint,
                            backoff(
                                Duration::from_secs(5),
                                remote.failures,
                                Duration::from_secs(60),
                            ),
                            Duration::from_secs(60),
                        );
                }
                entry.reason = "job_query_failure_backoff";
            }
        }
        let _ = flight.done.send(true);
    }
}

enum Outcome {
    Success,
    Failed,
    Skipped(&'static str),
    Remote { marker: u64, terminal: bool },
}
impl Permit {
    pub fn complete(mut self, success: bool) {
        self.owner.finish_now(
            &self.endpoint,
            self.serial,
            if success {
                Outcome::Success
            } else {
                Outcome::Failed
            },
        );
        self.finished = true;
    }
    pub fn skipped(mut self) {
        self.finish_skipped("endpoint_busy_or_state_changed");
    }
    pub(crate) fn unsettled(mut self) {
        self.finish_skipped("unsettled_job_cache_only");
    }
    pub(crate) fn deferred_agent_busy(mut self) {
        self.finish_skipped("agent_busy_yielded");
    }
    fn finish_skipped(&mut self, reason: &'static str) {
        self.owner
            .finish_now(&self.endpoint, self.serial, Outcome::Skipped(reason));
        self.finished = true;
    }
    pub fn remote(mut self, state: i32, reasons: &[String], terminal: bool) {
        let marker = fingerprint_hash(&format!("{state}:{reasons:?}"));
        self.owner.finish_now(
            &self.endpoint,
            self.serial,
            Outcome::Remote { marker, terminal },
        );
        self.finished = true;
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        if !self.finished {
            self.owner
                .finish_now(&self.endpoint, self.serial, Outcome::Failed);
        }
    }
}

#[cfg(test)]
#[path = "polling_tests.rs"]
mod tests;
