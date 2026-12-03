//! Cross-platform pure state machine for OS background service status classification and
//! deadline-bounded stop confirmation (shared by Linux `systemd` and Windows SCM).
//!
//! Structural invariants:
//! 1. Query errors ALWAYS return `Err` — NEVER treated as `Stopped` (`Ok(false)`).
//! 2. `StopPending` is distinguished from `Running` so callers never clear recovery markers while
//!    a service is still shutting down, and stop loops wait through `StopPending` until `Stopped`
//!    or timeout.
//! 3. The stop confirmation deadline is captured BEFORE issuing the stop request so slow stop
//!    issuance cannot silently double the timeout.

use anyhow::{Result, bail};
use std::time::{Duration, Instant};

/// Win32 `SERVICE_STOPPED` (`0x00000001`).
pub const WIN_SERVICE_STOPPED: u32 = 1;
/// Win32 `SERVICE_STOP_PENDING` (`0x00000003`).
pub const WIN_SERVICE_STOP_PENDING: u32 = 3;

/// Tri-state OS background service runtime classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceRunState {
    /// Service is confirmed active/running (or starting/reloading).
    Running,
    /// Service is currently stopping (`deactivating` on systemd, `SERVICE_STOP_PENDING` on SCM).
    StopPending,
    /// Service is confirmed stopped or not installed.
    Stopped,
}

impl ServiceRunState {
    /// Returns `true` when the service is NOT confirmed stopped (i.e. `Running` or `StopPending`).
    pub fn is_active_or_stopping(self) -> bool {
        self != Self::Stopped
    }
}

/// Classifies a Win32 `SERVICE_STATUS.dwCurrentState` value into [`ServiceRunState`].
pub fn classify_windows_service_state(current_state: u32) -> ServiceRunState {
    match current_state {
        WIN_SERVICE_STOPPED => ServiceRunState::Stopped,
        WIN_SERVICE_STOP_PENDING => ServiceRunState::StopPending,
        _ => ServiceRunState::Running,
    }
}

/// Parses `systemctl is-active <unit>` stdout and exit code into [`ServiceRunState`].
///
/// Fails closed on unrecognized output so `systemctl` failures are never misread as `Stopped`.
pub fn parse_systemd_active_state(stdout: &str, exit_code: Option<i32>) -> Result<ServiceRunState> {
    match stdout.trim() {
        "active" | "activating" | "reloading" | "refreshing" => Ok(ServiceRunState::Running),
        "deactivating" => Ok(ServiceRunState::StopPending),
        "inactive" | "failed" | "unknown" => Ok(ServiceRunState::Stopped),
        "" if exit_code == Some(4) => Ok(ServiceRunState::Stopped),
        other => bail!(
            "无法识别系统服务状态（state={:?}, exit={:?}）",
            other,
            exit_code
        ),
    }
}

/// Stops a service and confirms it reaches [`ServiceRunState::Stopped`] within a SINGLE `timeout`
/// whose deadline starts BEFORE `issue_stop` is called.
///
/// - Returns `Ok(false)` ONLY when the initial status query confirms [`ServiceRunState::Stopped`].
/// - Returns `Ok(true)` ONLY when a subsequent status query confirms [`ServiceRunState::Stopped`].
/// - Waits through [`ServiceRunState::StopPending`] without treating it as stopped or erroring.
/// - Propagates query failures as `Err` (never misinterpreting them as `Stopped`).
pub fn stop_service_with_deadline<Q, I, S>(
    timeout: Duration,
    poll_interval: Duration,
    mut query: Q,
    mut issue_stop: I,
    mut sleep: S,
) -> Result<bool>
where
    Q: FnMut() -> Result<ServiceRunState>,
    I: FnMut() -> Result<()>,
    S: FnMut(Duration),
{
    let initial = query()?;
    if initial == ServiceRunState::Stopped {
        return Ok(false);
    }

    // Capture the confirmation deadline BEFORE issuing the stop command so stop issuance and
    // shutdown confirmation share one bounded budget.
    let deadline = Instant::now() + timeout;

    if initial == ServiceRunState::Running {
        issue_stop()?;
    }

    let mut last_query_err: Option<anyhow::Error>;
    loop {
        match query() {
            Ok(ServiceRunState::Stopped) => return Ok(true),
            Ok(ServiceRunState::Running | ServiceRunState::StopPending) => {
                last_query_err = None;
            }
            Err(err) => {
                last_query_err = Some(err);
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        sleep(poll_interval.min(remaining));
    }

    if let Some(err) = last_query_err {
        return Err(err);
    }
    crate::runtime_status::verify_stop_reached(false, timeout.as_secs())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn b8_systemd_state_parser_distinguishes_deactivating_and_rejects_garbage() {
        assert_eq!(
            parse_systemd_active_state("active\n", Some(0)).unwrap(),
            ServiceRunState::Running
        );
        assert_eq!(
            parse_systemd_active_state("deactivating\n", Some(3)).unwrap(),
            ServiceRunState::StopPending
        );
        assert_eq!(
            parse_systemd_active_state("inactive\n", Some(3)).unwrap(),
            ServiceRunState::Stopped
        );
        assert_eq!(
            parse_systemd_active_state("failed\n", Some(3)).unwrap(),
            ServiceRunState::Stopped
        );
        assert_eq!(
            parse_systemd_active_state("", Some(4)).unwrap(),
            ServiceRunState::Stopped
        );
        assert!(parse_systemd_active_state("bus-error", Some(1)).is_err());
        assert!(parse_systemd_active_state("", Some(1)).is_err());
    }

    #[test]
    fn b8_windows_query_failure_returns_err_and_never_ok_false() {
        let res = stop_service_with_deadline(
            Duration::from_millis(100),
            Duration::from_millis(10),
            || bail!("QueryServiceStatus failed (error 5)"),
            || unreachable!("must not issue stop on initial query failure"),
            |_| {},
        );
        assert!(
            res.is_err(),
            "QueryServiceStatus error must return Err, never Ok(false), got {res:?}"
        );
    }

    #[test]
    fn b8_stop_pending_waits_until_stopped_or_times_out() {
        // 1. Starts in StopPending -> skips issue_stop, polls until Stopped -> Ok(true).
        let mut states = VecDeque::from([
            Ok(ServiceRunState::StopPending),
            Ok(ServiceRunState::StopPending),
            Ok(ServiceRunState::Stopped),
        ]);
        let mut stop_calls = 0usize;
        let res = stop_service_with_deadline(
            Duration::from_secs(2),
            Duration::from_millis(5),
            || states.pop_front().unwrap_or(Ok(ServiceRunState::Stopped)),
            || {
                stop_calls += 1;
                Ok(())
            },
            std::thread::sleep,
        )
        .unwrap();
        assert!(res, "StopPending -> Stopped must return Ok(true)");
        assert_eq!(stop_calls, 0, "StopPending must not re-issue stop command");

        // 2. Stays in StopPending past timeout -> Err (timeout), NEVER Ok(false) or Ok(true).
        let err = stop_service_with_deadline(
            Duration::from_millis(40),
            Duration::from_millis(10),
            || Ok(ServiceRunState::StopPending),
            || Ok(()),
            std::thread::sleep,
        )
        .unwrap_err();
        assert!(err.to_string().contains("超时"), "err={err}");
    }

    #[test]
    fn b8_stop_deadline_starts_before_issuing_stop_command() {
        // Issue stop consumes 60ms of an 80ms budget; total elapsed must stay close to 80ms
        // rather than 60ms + 80ms = 140ms.
        let started = Instant::now();
        let err = stop_service_with_deadline(
            Duration::from_millis(80),
            Duration::from_millis(15),
            || Ok(ServiceRunState::Running),
            || {
                std::thread::sleep(Duration::from_millis(60));
                Ok(())
            },
            std::thread::sleep,
        )
        .unwrap_err();
        let elapsed = started.elapsed();
        assert!(err.to_string().contains("超时"), "err={err}");
        assert!(
            elapsed < Duration::from_millis(125),
            "deadline must start before issue_stop, elapsed={elapsed:?}"
        );
    }

    #[test]
    fn b8_windows_state_classifier_maps_stopped_pending_running() {
        assert_eq!(
            classify_windows_service_state(WIN_SERVICE_STOPPED),
            ServiceRunState::Stopped
        );
        assert_eq!(
            classify_windows_service_state(WIN_SERVICE_STOP_PENDING),
            ServiceRunState::StopPending
        );
        assert_eq!(classify_windows_service_state(4), ServiceRunState::Running);
    }
}
