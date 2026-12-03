//! Sliding-window rate limiter for agent enrollment attempts (`POST /api/agents/enroll`).

use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    time::{Duration, Instant},
};

pub const ENROLL_WINDOW: Duration = Duration::from_secs(60);
pub const ENROLL_SOURCE_LIMIT: usize = 10;
pub const ENROLL_GLOBAL_LIMIT: usize = 30;
const MAX_ENROLL_SOURCES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EnrollSource {
    Ip(IpAddr),
    Unknown,
}

#[derive(Default)]
pub(crate) struct EnrollRateLimiter {
    global_failures: VecDeque<Instant>,
    source_failures: HashMap<EnrollSource, VecDeque<Instant>>,
    pub(crate) time_offset: Duration,
}

impl EnrollRateLimiter {
    fn now(&self) -> Instant {
        Instant::now() + self.time_offset
    }

    fn prune(&mut self, at: Instant) {
        while self
            .global_failures
            .front()
            .is_some_and(|t| at.saturating_duration_since(*t) >= ENROLL_WINDOW)
        {
            self.global_failures.pop_front();
        }
        self.source_failures.retain(|_, q| {
            while q
                .front()
                .is_some_and(|t| at.saturating_duration_since(*t) >= ENROLL_WINDOW)
            {
                q.pop_front();
            }
            !q.is_empty()
        });
    }

    fn retry_after(q: &VecDeque<Instant>, at: Instant) -> u64 {
        q.front()
            .map(|oldest| {
                let elapsed = at.saturating_duration_since(*oldest);
                ENROLL_WINDOW
                    .saturating_sub(elapsed)
                    .as_millis()
                    .div_ceil(1000) as u64
            })
            .unwrap_or(ENROLL_WINDOW.as_secs())
            .clamp(1, ENROLL_WINDOW.as_secs())
    }

    pub(crate) fn check(&mut self, source: &EnrollSource) -> Option<u64> {
        let at = self.now();
        self.prune(at);
        let src_wait = self
            .source_failures
            .get(source)
            .filter(|q| q.len() >= ENROLL_SOURCE_LIMIT)
            .map(|q| Self::retry_after(q, at));
        let global_wait = (self.global_failures.len() >= ENROLL_GLOBAL_LIMIT)
            .then(|| Self::retry_after(&self.global_failures, at));
        match (src_wait, global_wait) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    pub(crate) fn record_failure(&mut self, source: EnrollSource) {
        let at = self.now();
        self.prune(at);
        self.global_failures.push_back(at);
        if !self.source_failures.contains_key(&source)
            && self.source_failures.len() >= MAX_ENROLL_SOURCES
            && let Some(oldest) = self
                .source_failures
                .iter()
                .min_by_key(|(_, q)| q.back().copied())
                .map(|(k, _)| k.clone())
        {
            self.source_failures.remove(&oldest);
        }
        self.source_failures
            .entry(source)
            .or_default()
            .push_back(at);
    }
}
