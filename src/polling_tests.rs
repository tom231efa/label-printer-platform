use super::*;

fn run(decision: ProbeDecision) -> Permit {
    match decision {
        ProbeDecision::Run(permit) => permit,
        _ => panic!("expected a single new query"),
    }
}
fn finish_at(mut permit: Permit, outcome: Outcome, now: Instant) {
    permit
        .owner
        .finish(&permit.endpoint, permit.serial, outcome, now);
    permit.finished = true;
}

#[test]
fn first_probe_stagger_is_deterministic_bounded_and_spread_across_endpoints() {
    let now = Instant::now();
    let max_stagger = Duration::from_millis(FIRST_PROBE_STAGGER_MAX_MS);
    let mut offsets = std::collections::HashSet::new();
    for id in 1..=100 {
        let endpoint = format!("tcp://192.0.2.{id}:9100");
        let a = Entry::new(&endpoint, "fp", now);
        let b = Entry::new(&endpoint, "fp", now);
        let delay = a.next_background - now;
        assert_eq!(delay, b.next_background - now);
        assert!(delay <= max_stagger);
        assert!(delay < BACKGROUND_POLL_INTERVAL);
        offsets.insert(delay);
    }
    assert!(
        offsets.len() > 90,
        "different endpoints should not fire their initial probe in the same instant"
    );
    let polling = Polling::default();
    let snapshot = polling.snapshot("tcp://192.0.2.1:9100");
    assert_eq!(snapshot.idle_interval_seconds, 15);
    assert_eq!(snapshot.idle_max_interval_seconds, 15);
}

#[test]
fn concurrent_refreshes_share_a_flight_and_manual_queries_are_never_rate_limited() {
    let polling = Arc::new(Polling::default());
    let now = Instant::now();
    let permit = run(polling.begin_probe_at("one", "a", ProbeSource::Manual, now));
    for _ in 0..100 {
        assert!(matches!(
            polling.begin_probe_at("one", "a", ProbeSource::Manual, now),
            ProbeDecision::Coalesced(_)
        ));
    }
    let completed = now + Duration::from_secs(3);
    finish_at(permit, Outcome::Success, completed);
    // Background rounds wait a full 15 s after the manual query; manual queries run immediately.
    assert!(matches!(
        polling.begin_probe_at(
            "one",
            "a",
            ProbeSource::Background,
            completed + Duration::from_millis(14_999)
        ),
        ProbeDecision::Cached
    ));
    for _ in 0..5 {
        let next = run(polling.begin_probe_at("one", "a", ProbeSource::Manual, completed));
        finish_at(next, Outcome::Success, completed);
    }
    let due = run(polling.begin_probe_at(
        "one",
        "a",
        ProbeSource::Background,
        completed + BACKGROUND_POLL_INTERVAL,
    ));
    finish_at(due, Outcome::Success, completed + BACKGROUND_POLL_INTERVAL);
}

#[test]
fn manual_sync_resets_background_timer_for_both_online_and_offline_devices() {
    let polling = Arc::new(Polling::default());
    let t0 = Instant::now();
    // Initial probe finishes at t0 -> next background probe due at t0 + 15s.
    let first = run(polling.begin_probe_at("printer-a", "fp", ProbeSource::Manual, t0));
    finish_at(first, Outcome::Success, t0);

    // At t0 + 10s, a manual sync runs and finishes at t0 + 11s -> resets next background to t0 + 26s.
    let manual = run(polling.begin_probe_at(
        "printer-a",
        "fp",
        ProbeSource::Manual,
        t0 + Duration::from_secs(10),
    ));
    let manual_done = t0 + Duration::from_secs(11);
    finish_at(manual, Outcome::Success, manual_done);

    assert!(matches!(
        polling.begin_probe_at(
            "printer-a",
            "fp",
            ProbeSource::Background,
            t0 + Duration::from_secs(15)
        ),
        ProbeDecision::Cached
    ));
    assert!(matches!(
        polling.begin_probe_at(
            "printer-a",
            "fp",
            ProbeSource::Background,
            t0 + Duration::from_secs(25)
        ),
        ProbeDecision::Cached
    ));
    let bg = run(polling.begin_probe_at(
        "printer-a",
        "fp",
        ProbeSource::Background,
        manual_done + BACKGROUND_POLL_INTERVAL,
    ));
    let bg_done = manual_done + BACKGROUND_POLL_INTERVAL;
    finish_at(bg, Outcome::Success, bg_done);

    // A failed manual sync at bg_done + 7s also resets the background timer to +15s from failure.
    let failed_manual = run(polling.begin_probe_at(
        "printer-a",
        "fp",
        ProbeSource::Manual,
        bg_done + Duration::from_secs(7),
    ));
    let failed_done = bg_done + Duration::from_secs(8);
    finish_at(failed_manual, Outcome::Failed, failed_done);

    assert!(matches!(
        polling.begin_probe_at(
            "printer-a",
            "fp",
            ProbeSource::Background,
            bg_done + BACKGROUND_POLL_INTERVAL
        ),
        ProbeDecision::Cached
    ));
    assert!(matches!(
        polling.begin_probe_at(
            "printer-a",
            "fp",
            ProbeSource::Background,
            failed_done + Duration::from_secs(14)
        ),
        ProbeDecision::Cached
    ));
    let retry = run(polling.begin_probe_at(
        "printer-a",
        "fp",
        ProbeSource::Background,
        failed_done + BACKGROUND_POLL_INTERVAL,
    ));
    finish_at(
        retry,
        Outcome::Success,
        failed_done + BACKGROUND_POLL_INTERVAL,
    );
}

#[test]
fn offline_background_probes_stay_at_fifteen_seconds_without_backoff() {
    let polling = Arc::new(Polling::default());
    let mut now = Instant::now();
    for count in 1..=8 {
        let source = if count == 1 {
            ProbeSource::Manual
        } else {
            ProbeSource::Background
        };
        let permit = run(polling.begin_probe_at("offline", "a", source, now));
        finish_at(permit, Outcome::Failed, now);
        let registry = polling.registry.lock().unwrap();
        let entry = registry.entries.get("offline").unwrap();
        assert_eq!(entry.next_background - now, BACKGROUND_POLL_INTERVAL);
        assert_eq!(entry.failures, count);
        assert_eq!(entry.reason, "offline_retry");
        drop(registry);
        assert!(matches!(
            polling.begin_probe_at(
                "offline",
                "a",
                ProbeSource::Background,
                now + Duration::from_millis(14_999)
            ),
            ProbeDecision::Cached
        ));
        now += BACKGROUND_POLL_INTERVAL;
    }
    let permit = run(polling.begin_probe_at("offline", "a", ProbeSource::Manual, now));
    finish_at(permit, Outcome::Success, now);
    let registry = polling.registry.lock().unwrap();
    let entry = &registry.entries["offline"];
    assert_eq!(entry.failures, 0);
    assert_eq!(entry.reason, "healthy_cache");
    assert_eq!(entry.next_background - now, BACKGROUND_POLL_INTERVAL);
}

#[tokio::test]
async fn canceled_probe_wakes_coalesced_readers_and_schedules_fifteen_second_retry() {
    let polling = Arc::new(Polling::default());
    let permit = run(polling.begin_probe("one", "a", ProbeSource::Manual));
    let ProbeDecision::Coalesced(mut receiver) =
        polling.begin_probe("one", "a", ProbeSource::Manual)
    else {
        panic!("not merged");
    };
    drop(permit);
    receiver.changed().await.unwrap();
    assert!(*receiver.borrow());
    let snapshot = polling.snapshot("one");
    assert_eq!(snapshot.idle_interval_seconds, 15);
    assert_eq!(snapshot.idle_max_interval_seconds, 15);
    assert_eq!(snapshot.reason, "offline_retry");
    assert_eq!(snapshot.consecutive_failures, 1);
    assert!(snapshot.next_background_in_seconds.unwrap() <= 15);
    assert!(!snapshot.in_flight);
}

#[test]
fn remote_unchanged_backoff_resets_on_progress_and_never_exceeds_failure_cap() {
    let polling = Arc::new(Polling::default());
    let mut now = Instant::now();
    for stable in 0..6_u32 {
        let permit = polling.begin_remote_at("ipp", "a", "job", now).unwrap();
        assert!(polling.begin_remote_at("ipp", "a", "job", now).is_none());
        finish_at(
            permit,
            Outcome::Remote {
                marker: 5,
                terminal: false,
            },
            now,
        );
        let registry = polling.registry.lock().unwrap();
        let remote = registry.entries["ipp"].remote.as_ref().unwrap();
        let delay = remote.due - now;
        assert!(delay >= Duration::from_secs((2 * 2_u64.pow(stable)).min(15)));
        assert!(delay <= Duration::from_secs(15));
        now = remote.due;
    }
    let permit = polling.begin_remote_at("ipp", "a", "job", now).unwrap();
    finish_at(
        permit,
        Outcome::Remote {
            marker: 6,
            terminal: false,
        },
        now,
    );
    {
        let registry = polling.registry.lock().unwrap();
        let remote = registry.entries["ipp"].remote.as_ref().unwrap();
        assert_eq!(remote.stable, 0);
        assert!(remote.due - now <= Duration::from_millis(2400));
        now = remote.due;
    }
    for failure in 1..=8 {
        let permit = polling.begin_remote_at("ipp", "a", "job", now).unwrap();
        finish_at(permit, Outcome::Failed, now);
        let registry = polling.registry.lock().unwrap();
        let remote = registry.entries["ipp"].remote.as_ref().unwrap();
        assert!(
            remote.due - now >= backoff(Duration::from_secs(5), failure, Duration::from_secs(60))
        );
        assert!(remote.due - now <= Duration::from_secs(60));
        now = remote.due;
    }
    let permit = polling.begin_remote_at("ipp", "a", "job", now).unwrap();
    finish_at(
        permit,
        Outcome::Remote {
            marker: 9,
            terminal: true,
        },
        now,
    );
    assert!(
        polling.registry.lock().unwrap().entries["ipp"]
            .remote
            .is_none()
    );
}

#[test]
fn changed_configuration_does_not_share_an_old_flight_or_old_cached_result() {
    let polling = Arc::new(Polling::default());
    let now = Instant::now();
    let permit = run(polling.begin_probe_at("one", "old", ProbeSource::Manual, now));
    assert!(matches!(
        polling.begin_probe_at("one", "new", ProbeSource::Manual, now),
        ProbeDecision::Cached
    ));
    finish_at(permit, Outcome::Success, now);
    let new = run(polling.begin_probe_at("one", "new", ProbeSource::Manual, now));
    finish_at(new, Outcome::Success, now);
    assert_eq!(
        polling.registry.lock().unwrap().entries["one"].fingerprint,
        "new"
    );
}

#[test]
fn preflight_activity_paces_background_rounds_but_not_explicit_queries() {
    let polling = Arc::new(Polling::default());
    polling.record_activity("one", "a", true);
    assert!(matches!(
        polling.begin_probe("one", "a", ProbeSource::Background),
        ProbeDecision::Cached
    ));
    let snap = polling.snapshot("one");
    assert_eq!(snap.reason, "print_activity_cooldown");
    assert!(snap.next_background_in_seconds.unwrap() <= 15);
    let manual = run(polling.begin_probe("one", "a", ProbeSource::Manual));
    manual.unsettled();
    let unsettled_snap = polling.snapshot("one");
    assert_eq!(unsettled_snap.reason, "unsettled_job_cache_only");
    assert!(unsettled_snap.next_background_in_seconds.unwrap() <= 15);
}
