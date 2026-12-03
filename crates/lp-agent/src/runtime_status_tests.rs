use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("lp-agent-rtstatus-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn b9_runtime_status_tracker_reports_live_writes_and_ignores_stale_or_dead_pid() {
    let dir = temp_dir("busy");
    {
        let tracker = RuntimeStatusTracker::new(&dir);
        assert_eq!(read_active_print_count(&dir), Some(0));
        tracker.sync_active_writes(2);
        assert_eq!(read_active_print_count(&dir), Some(2));
        tracker.sync_active_writes(0);
        assert_eq!(read_active_print_count(&dir), Some(0));
    }
    assert!(
        !dir.join(RUNTIME_STATUS_FILE).exists(),
        "dropping tracker must remove runtime_status.json"
    );

    let me = current_process_identity().unwrap();
    // Long-running job (>600s) owned by a confirmed-live process identity MUST stay reported as
    // active instead of expiring to None (idle).
    let long_running = RuntimeStatus {
        pid: me.pid,
        start_time: Some(me.start_time),
        boot_id: me.boot_id.clone(),
        active_writes: 1,
        updated_at: unix_now() - 601,
    };
    fs::write(
        dir.join(RUNTIME_STATUS_FILE),
        serde_json::to_vec(&long_running).unwrap(),
    )
    .unwrap();
    assert_eq!(
        read_active_print_count(&dir),
        Some(1),
        "live process with >600s old timestamp must remain reported as busy"
    );

    // Same for `.setup-draining`: >600s old marker owned by a confirmed-live process stays true.
    let long_drain = SetupDrainingMarker {
        pid: me.pid,
        start_time: Some(me.start_time),
        boot_id: me.boot_id.clone(),
        created_at: unix_now() - 601,
    };
    fs::write(
        dir.join(SETUP_DRAINING_MARKER_FILE),
        serde_json::to_vec(&long_drain).unwrap(),
    )
    .unwrap();
    assert!(
        is_setup_draining(&dir),
        "live process draining marker older than 600s must remain draining"
    );
    let _ = fs::remove_file(dir.join(SETUP_DRAINING_MARKER_FILE));

    // Reused PID (mismatched start_time) must be ignored.
    let reused = RuntimeStatus {
        pid: me.pid,
        start_time: Some(me.start_time.saturating_sub(1)),
        boot_id: me.boot_id,
        active_writes: 1,
        updated_at: unix_now(),
    };
    fs::write(
        dir.join(RUNTIME_STATUS_FILE),
        serde_json::to_vec(&reused).unwrap(),
    )
    .unwrap();
    assert_eq!(read_active_print_count(&dir), None);

    // Dead PID must be ignored.
    let dead = RuntimeStatus {
        pid: 999_999_999,
        start_time: Some(12345),
        boot_id: None,
        active_writes: 1,
        updated_at: unix_now(),
    };
    fs::write(
        dir.join(RUNTIME_STATUS_FILE),
        serde_json::to_vec(&dead).unwrap(),
    )
    .unwrap();
    assert_eq!(read_active_print_count(&dir), None);
    assert_eq!(
        read_active_print_status(&dir),
        ActivePrintStatus::StaleOwner
    );

    // Dead PID with active_writes == 0 MUST ALSO report StaleOwner (never Live(0)).
    let dead_idle = RuntimeStatus {
        pid: 999_999_999,
        start_time: Some(12345),
        boot_id: None,
        active_writes: 0,
        updated_at: unix_now(),
    };
    fs::write(
        dir.join(RUNTIME_STATUS_FILE),
        serde_json::to_vec(&dead_idle).unwrap(),
    )
    .unwrap();
    assert_eq!(
        read_active_print_status(&dir),
        ActivePrintStatus::StaleOwner
    );
    assert_eq!(read_active_print_count(&dir), None);

    // Corrupt JSON reports Corrupt; missing file reports Missing.
    fs::write(dir.join(RUNTIME_STATUS_FILE), b"{bad").unwrap();
    assert_eq!(read_active_print_status(&dir), ActivePrintStatus::Corrupt);
    fs::remove_file(dir.join(RUNTIME_STATUS_FILE)).unwrap();
    assert_eq!(read_active_print_status(&dir), ActivePrintStatus::Missing);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn r4_service_startup_clears_stale_paused_marker_but_keeps_live_marker() {
    let _guard = crate::logging::test_global_logger_lock().blocking_lock();
    let dir = temp_dir("svc-start-clear-paused");
    let stale = SetupPausedMarker {
        pid: 999_999_999,
        start_time: Some(1),
        boot_id: None,
        paused_at: unix_now() - 20,
    };
    fs::write(
        dir.join(SETUP_PAUSED_MARKER_FILE),
        serde_json::to_vec(&stale).unwrap(),
    )
    .unwrap();
    assert!(clear_stale_paused_marker_on_service_start(&dir));
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());

    // Live pause marker owned by current process must NOT be cleared.
    write_paused_marker(&dir).unwrap();
    assert!(!clear_stale_paused_marker_on_service_start(&dir));
    assert!(dir.join(SETUP_PAUSED_MARKER_FILE).exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b9_paused_marker_distinguishes_live_creator_from_crashed_and_reused_pid() {
    let dir = temp_dir("marker");
    assert!(!is_paused_marker_stale(&dir));

    write_paused_marker(&dir).unwrap();
    let written = read_paused_marker(&dir).unwrap();
    assert!(written.start_time.is_some());
    assert!(
        !is_paused_marker_stale(&dir),
        "marker owned by current live process instance is not stale"
    );

    // Reused PID (same PID as live process, different start_time) MUST be stale.
    let reused = SetupPausedMarker {
        pid: std::process::id(),
        start_time: Some(written.start_time.unwrap().saturating_sub(1)),
        boot_id: written.boot_id.clone(),
        paused_at: unix_now() - 10,
    };
    fs::write(
        dir.join(SETUP_PAUSED_MARKER_FILE),
        serde_json::to_vec(&reused).unwrap(),
    )
    .unwrap();
    assert!(is_paused_marker_stale(&dir));

    // Legacy marker without start_time MUST be treated as stale.
    let no_start = SetupPausedMarker {
        pid: std::process::id(),
        start_time: None,
        boot_id: None,
        paused_at: unix_now() - 10,
    };
    fs::write(
        dir.join(SETUP_PAUSED_MARKER_FILE),
        serde_json::to_vec(&no_start).unwrap(),
    )
    .unwrap();
    assert!(is_paused_marker_stale(&dir));

    // Dead PID MUST be stale.
    let crashed = SetupPausedMarker {
        pid: 999_999_999,
        start_time: Some(42),
        boot_id: None,
        paused_at: unix_now() - 10,
    };
    fs::write(
        dir.join(SETUP_PAUSED_MARKER_FILE),
        serde_json::to_vec(&crashed).unwrap(),
    )
    .unwrap();
    assert!(is_paused_marker_stale(&dir));

    clear_paused_marker(&dir).unwrap();
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b8_proc_stat_parser_and_identity_matcher_cover_spaces_parens_and_reboots() {
    let sample = "12345 (lp-agent (setup)) S 1 12345 12345 0 -1 4194304 10 0 0 0 0 0 0 0 20 0 1 0 98765432 1000 100";
    assert_eq!(parse_linux_proc_stat(sample), Some(('S', 98_765_432)));

    let rec = ProcessIdentity {
        pid: 42,
        start_time: 1000,
        boot_id: Some("boot-a".into()),
    };
    assert!(check_identity_match(
        Some(&rec),
        ProcessQueryResult::Alive(rec.clone()),
        Some("boot-a")
    ));
    // Reused PID (same PID, later start_time)
    assert!(!check_identity_match(
        Some(&rec),
        ProcessQueryResult::Alive(ProcessIdentity {
            pid: 42,
            start_time: 2000,
            boot_id: Some("boot-a".into()),
        }),
        Some("boot-a")
    ));
    // Host reboot (same PID & start_time, new boot_id)
    assert!(!check_identity_match(
        Some(&rec),
        ProcessQueryResult::Alive(ProcessIdentity {
            pid: 42,
            start_time: 1000,
            boot_id: Some("boot-b".into()),
        }),
        Some("boot-b")
    ));
    // Missing start_time (None)
    assert!(!check_identity_match(
        None,
        ProcessQueryResult::Alive(rec),
        Some("boot-a")
    ));
}

#[test]
fn b8_setup_process_lock_and_drain_guard_lifecycle() {
    let _guard = crate::logging::test_global_logger_lock().blocking_lock();
    let dir_a = temp_dir("lock-drain-a");
    let dir_b = temp_dir("lock-drain-b");
    let lock1 = SetupProcessLock::try_acquire(&dir_a)
        .unwrap()
        .expect("first setup lock must succeed");
    assert!(
        SetupProcessLock::try_acquire(&dir_a).unwrap().is_none(),
        "second concurrent setup lock in same state_dir must return None"
    );
    assert!(
        SetupProcessLock::try_acquire(&dir_b).unwrap().is_none(),
        "second concurrent setup lock in DIFFERENT state_dir must also be blocked by host mutex"
    );
    assert!(!is_setup_draining(&dir_a));
    {
        let drain = SetupDrainGuard::enter(&dir_a, &lock1).unwrap();
        assert!(is_setup_draining(&dir_a));
        // Overwrite created_at to an older timestamp and verify refresh() advances it.
        let mut parsed: SetupDrainingMarker = serde_json::from_str(
            &fs::read_to_string(dir_a.join(SETUP_DRAINING_MARKER_FILE)).unwrap(),
        )
        .unwrap();
        parsed.created_at = unix_now() - 700;
        fs::write(
            dir_a.join(SETUP_DRAINING_MARKER_FILE),
            serde_json::to_vec(&parsed).unwrap(),
        )
        .unwrap();
        assert!(is_setup_draining(&dir_a));
        drain.refresh().unwrap();
        let refreshed: SetupDrainingMarker = serde_json::from_str(
            &fs::read_to_string(dir_a.join(SETUP_DRAINING_MARKER_FILE)).unwrap(),
        )
        .unwrap();
        assert!(refreshed.created_at > parsed.created_at);
    }
    assert!(!is_setup_draining(&dir_a));
    drop(lock1);
    let _lock2 = SetupProcessLock::try_acquire(&dir_b)
        .unwrap()
        .expect("acquiring in dir_b after dir_a drops must succeed");
    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}

#[test]
fn b9_verify_stop_reached_rejects_timeout_instead_of_returning_ok() {
    assert!(verify_stop_reached(true, 30).is_ok());
    let err = verify_stop_reached(false, 30).unwrap_err();
    assert!(err.to_string().contains("超时"), "err={err}");
}
