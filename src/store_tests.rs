use super::*;
use crate::model::PrinterInput;

fn setup() -> (Store, Printer) {
    let db = Store::open(Path::new(":memory:")).unwrap();
    let p = db
        .add_printer(PrinterInput {
            name: "测试网络队列".into(),
            manufacturer: "测试模拟器".into(),
            model: "simulator".into(),
            location: "".into(),
            adapter: "raw_tcp".into(),
            endpoint: "tcp://192.0.2.10:9100".into(),
            web_url: None,
            media_width_mm: None,
            enabled: true,
        })
        .unwrap();
    (db, p)
}

fn job(printer: &Printer, name: &str) -> Job {
    Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: printer.id.clone(),
        name: name.into(),
        document_format: "application/octet-stream".into(),
        copies: 1,
        status: "queued".into(),
        created_at: now(),
        updated_at: now(),
        remote_job_id: None,
        detail: None,
        payload_sha256: "fixture-hash".into(),
        payload_bytes: 3,
        target_fingerprint: printer.config.target_fingerprint(),
        recovery: None,
        native: None,
        priority: crate::model::default_priority(),
        queue_order: 0,
        batch_id: None,
    }
}

#[test]
fn delayed_probe_cannot_overwrite_a_reconfigured_printer() {
    let (db, printer) = setup();
    let previous_target = printer.config.target_fingerprint();
    let mut replacement = printer.config.clone();
    replacement.endpoint = "tcp://192.0.2.11:9100".into();
    let current = db
        .replace_printer(&printer.id, replacement)
        .unwrap()
        .unwrap();
    db.probe_result(
        &printer.id,
        &previous_target,
        "ready",
        Some(serde_json::json!({"stale":true})),
        None,
    )
    .unwrap();
    assert_ne!(
        db.printer(&printer.id).unwrap().unwrap().capabilities["stale"],
        true
    );
    db.probe_result(
        &printer.id,
        &current.config.target_fingerprint(),
        "ready",
        Some(serde_json::json!({"current":true})),
        None,
    )
    .unwrap();
    db.probe_result(
        &printer.id,
        &previous_target,
        "offline",
        None,
        Some("late old failure".into()),
    )
    .unwrap();
    let saved = db.printer(&printer.id).unwrap().unwrap();
    assert_eq!(saved.status, "ready");
    assert_eq!(saved.capabilities["current"], true);
    assert!(saved.last_error.is_none());
}

#[test]
fn idempotency_is_persistent_and_rejects_changed_content() {
    let (db, p) = setup();
    let first = db
        .enqueue(job(&p, "first"), b"abc", "stable-key", "fingerprint-a")
        .unwrap()
        .unwrap();
    assert!(first.1);
    let second = db
        .enqueue(job(&p, "first"), b"abc", "stable-key", "fingerprint-a")
        .unwrap()
        .unwrap();
    assert!(!second.1);
    assert_eq!(first.0.id, second.0.id);
    assert!(
        db.enqueue(job(&p, "changed"), b"abc", "stable-key", "fingerprint-b")
            .unwrap()
            .is_none()
    );
    assert_eq!(db.jobs(&Page::default()).unwrap()["total"], 1);
}

#[test]
fn unresolved_submission_blocks_device_until_manual_resolution() {
    let (db, p) = setup();
    for n in 0..2 {
        db.enqueue(job(&p, "queue"), b"abc", &format!("key-{n}"), "f")
            .unwrap();
    }
    let first = db.claim().unwrap().unwrap().0;
    assert!(db.claim().unwrap().is_none());
    db.transition(
        &first.id,
        &["sending"],
        "needs_review",
        None,
        "uncertain",
        "test",
    )
    .unwrap();
    assert!(db.claim().unwrap().is_none());
    db.transition(
        &first.id,
        &["needs_review"],
        "completed",
        None,
        "manual",
        "test",
    )
    .unwrap();
    assert!(db.claim().unwrap().is_some());
}

#[test]
fn target_changes_and_deletion_cannot_reroute_pending_prints() {
    let (db, p) = setup();
    db.enqueue(job(&p, "queue"), b"abc", "key-change", "f")
        .unwrap();
    let mut changed = p.config.clone();
    changed.endpoint = "tcp://192.0.2.11:9100".into();
    assert!(db.replace_printer(&p.id, changed).is_err());
    assert!(db.delete_printer(&p.id).is_err());
    let mut disabled = p.config;
    disabled.enabled = false;
    db.replace_printer(&p.id, disabled).unwrap();
    assert!(db.claim().unwrap().is_none());
}

#[test]
fn duplicate_endpoint_and_out_of_order_transition_are_rejected() {
    let (db, p) = setup();
    assert!(db.add_printer(p.config.clone()).is_err());
    let j = job(&p, "queue");
    db.enqueue(j.clone(), b"abc", "key-dupe", "f").unwrap();
    assert!(
        db.transition(&j.id, &["submitted"], "completed", None, "bad", "test")
            .unwrap()
            .is_none()
    );
    assert_eq!(db.job(&j.id).unwrap().unwrap().status, "queued");
}

#[test]
fn restart_quarantines_inflight_and_keeps_payload_and_idempotency() {
    let path = Path::new("work/tests").join(format!("recovery-{}.db", uuid::Uuid::new_v4()));
    let (source, p) = setup();
    let db = Store::open(&path).unwrap();
    let p = db.add_printer(p.config).unwrap();
    let j = job(&p, "restart");
    db.enqueue(j.clone(), b"abc", "key-recovery", "f").unwrap();
    db.claim().unwrap();
    db.lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_recovery BEFORE INSERT ON audit WHEN NEW.action='job.recovery'
         BEGIN SELECT RAISE(ABORT,'test audit failure'); END;",
        )
        .unwrap();
    drop(db);
    assert!(Store::open(&path).is_err());
    {
        let c = Connection::open(&path).unwrap();
        assert_eq!(load_job(&c, &j.id).unwrap().unwrap().status, "sending");
        c.execute_batch("DROP TRIGGER reject_recovery").unwrap();
    }
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.job(&j.id).unwrap().unwrap().status, "needs_review");
    assert_eq!(reopened.job_payload(&j.id).unwrap(), b"abc");
    assert!(reopened.claim().unwrap().is_none());
    assert!(
        !reopened
            .enqueue(j, b"abc", "key-recovery", "f")
            .unwrap()
            .unwrap()
            .1
    );
    drop(source);
    // Retain this non-secret fixture in ignored work/tests for inspection; no deletion.
}

#[test]
fn submitted_jobs_are_queryable_and_pagination_is_bounded() {
    let (db, p) = setup();
    let j = job(&p, "remote");
    db.enqueue(j.clone(), b"abc", "key-remote", "f").unwrap();
    db.claim().unwrap();
    db.transition(
        &j.id,
        &["sending"],
        "submitted",
        Some(17),
        "accepted",
        "test",
    )
    .unwrap();
    assert_eq!(db.pending_remote().unwrap()[0].remote_job_id, Some(17));
    assert_eq!(
        Page {
            limit: Some(999),
            offset: None,
            status: None
        }
        .bounds(),
        (200, 0)
    );
}

#[test]
fn job_list_filters_by_one_status_or_a_comma_separated_group() {
    let (db, p) = setup();
    let waiting = job(&p, "waiting");
    let review = job(&p, "review");
    db.enqueue(waiting.clone(), b"abc", "key-waiting", "f")
        .unwrap();
    db.enqueue(review.clone(), b"abc", "key-review", "f")
        .unwrap();
    db.transition(&review.id, &["queued"], "needs_review", None, "x", "test")
        .unwrap();
    let total = |status: Option<&str>| {
        db.jobs(&Page {
            status: status.map(Into::into),
            ..Default::default()
        })
        .unwrap()["total"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(total(None), 2);
    assert_eq!(total(Some("queued")), 1);
    assert_eq!(total(Some("needs_review,submitted_unconfirmed")), 1);
    assert_eq!(total(Some("queued, needs_review")), 2);
    assert_eq!(total(Some("completed' OR 1=1 --")), 0);
}

#[test]
fn enqueue_rejects_a_target_changed_after_payload_validation() {
    let (db, p) = setup();
    // Represents the API's validated snapshot before another administrator edit.
    let stale = job(&p, "validated against previous target");
    let mut replacement = p.config.clone();
    replacement.endpoint = "tcp://192.0.2.11:9100".into();
    let updated = db.replace_printer(&p.id, replacement).unwrap().unwrap();
    let failure = db
        .enqueue(stale, b"abc", "stale-target", "stale-fingerprint")
        .unwrap_err();
    assert!(failure.to_string().contains("已变化"));
    assert_eq!(db.jobs(&Page::default()).unwrap()["total"], 0);
    assert!(db.claim().unwrap().is_none());
    // Revalidation against the replacement can enqueue normally.
    db.enqueue(
        job(&updated, "revalidated target"),
        b"abc",
        "fresh-target",
        "fresh-fingerprint",
    )
    .unwrap()
    .unwrap();
    let (claimed, destination) = db.claim().unwrap().unwrap();
    assert_eq!(
        claimed.target_fingerprint,
        updated.config.target_fingerprint()
    );
    assert_eq!(destination.config.endpoint, updated.config.endpoint);
}

#[test]
fn second_store_cannot_recover_live_work_and_lock_lives_until_last_clone() {
    let path = Path::new("work/tests").join(format!("exclusive-{}.db", uuid::Uuid::new_v4()));
    let (_, source) = setup();
    let active = Store::open(&path).unwrap();
    let printer = active.add_printer(source.config).unwrap();
    let queued = job(&printer, "live work");
    active
        .enqueue(queued.clone(), b"abc", "exclusive-work", "f")
        .unwrap();
    active.claim().unwrap().unwrap();
    let audit_before = active.audits(&Page::default()).unwrap()["total"].clone();
    let retained = active.clone();
    let failure = Store::open(&path)
        .err()
        .expect("second store must not acquire live database");
    assert!(failure.to_string().contains("另一实例"));
    assert_eq!(active.job(&queued.id).unwrap().unwrap().status, "sending");
    assert_eq!(
        active.audits(&Page::default()).unwrap()["total"],
        audit_before
    );
    drop(active);
    assert!(
        Store::open(&path).is_err(),
        "a retained Store clone must hold the process lock"
    );
    assert_eq!(retained.job(&queued.id).unwrap().unwrap().status, "sending");
    drop(retained);
    let restarted = Store::open(&path).unwrap();
    assert_eq!(
        restarted.job(&queued.id).unwrap().unwrap().status,
        "needs_review"
    );
    // Retain the ignored, non-secret database fixture; no recursive deletion.
}

#[test]
fn every_submitted_job_is_polled_beyond_the_previous_hundred_job_limit() {
    let (db, source) = setup();
    let mut expected = std::collections::BTreeSet::new();
    for index in 0..101 {
        let mut config = source.config.clone();
        config.adapter = "ipp".into();
        config.endpoint = format!("ipp://192.0.2.10:{}/ipp/print", 10000 + index);
        let printer = db.add_printer(config).unwrap();
        let queued = job(&printer, "remote fixture");
        expected.insert(queued.id.clone());
        db.enqueue(queued.clone(), b"abc", &format!("remote-many-{index}"), "f")
            .unwrap();
        assert_eq!(db.claim().unwrap().unwrap().0.id, queued.id);
        db.transition(
            &queued.id,
            &["sending"],
            "submitted",
            Some(index + 1),
            "accepted",
            "test",
        )
        .unwrap()
        .unwrap();
    }
    let pending = db.pending_remote().unwrap();
    assert_eq!(pending.len(), 101);
    assert_eq!(
        pending
            .into_iter()
            .map(|job| job.id)
            .collect::<std::collections::BTreeSet<_>>(),
        expected
    );
}

#[test]
fn fresh_and_legacy_databases_record_schema_version_one() {
    let (mem, _) = setup();
    let mem_version: i32 = mem
        .lock()
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mem_version, SCHEMA_VERSION);

    // Simulate a legacy unversioned (user_version = 0) database created before queue columns existed.
    let path = Path::new("work/tests").join(format!("legacy-v0-{}.db", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let (_, source_printer) = setup();
    let legacy_job = job(&source_printer, "legacy-v0-job");
    {
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL);",
        )
        .unwrap();
        raw.execute(
            "INSERT INTO printers(id,data) VALUES(?1,?2)",
            params![
                source_printer.id,
                serde_json::to_string(&source_printer).unwrap()
            ],
        )
        .unwrap();
        // Legacy JSON had no `priority` or `queue_order` fields.
        let mut job_json = serde_json::to_value(&legacy_job).unwrap();
        job_json.as_object_mut().unwrap().remove("priority");
        job_json.as_object_mut().unwrap().remove("queue_order");
        raw.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                legacy_job.id,
                legacy_job.printer_id,
                legacy_job.status,
                legacy_job.created_at,
                job_json.to_string(),
                b"abc".as_slice(),
                "legacy-v0-key",
                "legacy-v0-fp"
            ],
        )
        .unwrap();
        let initial_version: i32 = raw
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(initial_version, 0);
    }

    let upgraded = Store::open(&path).unwrap();
    let version: i32 = upgraded
        .lock()
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    let loaded = upgraded.job(&legacy_job.id).unwrap().unwrap();
    assert_eq!(loaded.priority, 50);
    assert_eq!(loaded.queue_order, 1);
    drop(upgraded);

    // Reopening a version 1 database succeeds cleanly.
    let reopened = Store::open(&path).unwrap();
    let version_again: i32 = reopened
        .lock()
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version_again, SCHEMA_VERSION);
}

#[test]
fn v1_database_upgrades_to_v2_and_persists_platform_settings() {
    let path = Path::new("work/tests").join(format!("v1-to-v2-{}.db", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let (_, source_printer) = setup();
    let existing_job = job(&source_printer, "v1-existing-job");
    {
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 50, queue_order INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE audit(
               seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
               action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 3);
             PRAGMA user_version = 1;",
        )
        .unwrap();
        raw.execute(
            "INSERT INTO printers(id,data) VALUES(?1,?2)",
            params![
                source_printer.id,
                serde_json::to_string(&source_printer).unwrap()
            ],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint,priority,queue_order)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                existing_job.id,
                existing_job.printer_id,
                existing_job.status,
                existing_job.created_at,
                serde_json::to_string(&existing_job).unwrap(),
                b"abc".as_slice(),
                "v1-job-key",
                "v1-job-fp",
                50,
                1
            ],
        )
        .unwrap();
    }

    let upgraded = Store::open(&path).unwrap();
    let version: i32 = upgraded
        .lock()
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    assert_eq!(
        upgraded.job(&existing_job.id).unwrap().unwrap().name,
        "v1-existing-job"
    );
    assert_eq!(
        upgraded.scheduling_strategy().unwrap(),
        crate::scheduling::SchedulingStrategy::ModelAndMedia
    );
    upgraded
        .set_scheduling_strategy(crate::scheduling::SchedulingStrategy::WidthAndColor)
        .unwrap();
    assert_eq!(
        upgraded.scheduling_strategy().unwrap(),
        crate::scheduling::SchedulingStrategy::WidthAndColor
    );
    drop(upgraded);

    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened.scheduling_strategy().unwrap(),
        crate::scheduling::SchedulingStrategy::WidthAndColor
    );
}

#[test]
fn database_from_newer_schema_version_is_rejected_without_modification() {
    let future_version = SCHEMA_VERSION + 1;
    let path = Path::new("work/tests").join(format!(
        "newer-v{future_version}-{}.db",
        uuid::Uuid::new_v4()
    ));
    let (_, source) = setup();
    let queued_id = {
        let db = Store::open(&path).unwrap();
        let p = db.add_printer(source.config).unwrap();
        let j = job(&p, "future-inflight");
        db.enqueue(j.clone(), b"abc", "future-key", "f").unwrap();
        db.claim().unwrap().unwrap();
        db.lock()
            .unwrap()
            .execute_batch(&format!("PRAGMA user_version = {future_version};"))
            .unwrap();
        j.id
    };

    let error = Store::open(&path)
        .err()
        .expect("database with higher user_version must be rejected");
    let message = error.to_string();
    assert!(
        message.contains("过新") && message.contains(&future_version.to_string()),
        "{message}"
    );

    // Rejection must occur before touching user_version or recovering sending jobs.
    let raw = Connection::open(&path).unwrap();
    let version: i32 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, future_version);
    let status: String = raw
        .query_row("SELECT status FROM jobs WHERE id=?1", [&queued_id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(status, "sending");
}

#[test]
fn v2_database_upgrades_to_v3_and_preserves_jobs_and_settings() {
    let path = Path::new("work/tests").join(format!("v2-to-v3-{}.db", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let (_, source_printer) = setup();
    let mut existing_job = job(&source_printer, "v2-existing-job");
    existing_job.priority = 60;
    {
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 50, queue_order INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE audit(
               seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
               action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 5);
             CREATE TABLE platform_settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
             INSERT INTO platform_settings(key, value, updated_at) VALUES('scheduling_strategy', 'width_and_color', 123);
             PRAGMA user_version = 2;",
        )
        .unwrap();
        raw.execute(
            "INSERT INTO printers(id,data) VALUES(?1,?2)",
            params![
                source_printer.id,
                serde_json::to_string(&source_printer).unwrap()
            ],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint,priority,queue_order)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                existing_job.id,
                existing_job.printer_id,
                existing_job.status,
                existing_job.created_at,
                serde_json::to_string(&existing_job).unwrap(),
                b"abc".as_slice(),
                "v2-job-key",
                "v2-job-fp",
                60,
                2
            ],
        )
        .unwrap();
    }

    let upgraded = Store::open(&path).unwrap();
    {
        let c = upgraded.lock().unwrap();
        let version: i32 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let batches_exists: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='native_batches')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let variants_exists: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='native_batch_variants')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(batches_exists && variants_exists);
        let batch_col: Option<String> = c
            .query_row(
                "SELECT batch_id FROM jobs WHERE id=?1",
                [&existing_job.id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(batch_col.is_none());
    }
    let loaded = upgraded.job(&existing_job.id).unwrap().unwrap();
    assert_eq!(loaded.name, "v2-existing-job");
    assert_eq!(loaded.priority, 60);
    assert!(loaded.batch_id.is_none());
    assert_eq!(
        upgraded.scheduling_strategy().unwrap(),
        crate::scheduling::SchedulingStrategy::WidthAndColor
    );
}

#[test]
fn v3_database_upgrades_to_v4_adds_indexes_and_avoids_jobs_table_scan() {
    let path = Path::new("work/tests").join(format!("v3-to-v4-{}.db", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let (_, source_printer) = setup();
    let mut existing_job = job(&source_printer, "v3-existing-job");
    existing_job.priority = 70;
    existing_job.queue_order = 3;
    {
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 50, queue_order INTEGER NOT NULL DEFAULT 0,
               batch_id TEXT);
             CREATE INDEX jobs_dispatch ON jobs(status, created_at);
             CREATE INDEX jobs_printer ON jobs(printer_id, status);
             CREATE INDEX jobs_queue_order ON jobs(status, priority DESC, queue_order);
             CREATE INDEX jobs_queue_sequence ON jobs(queue_order);
             CREATE INDEX jobs_batch ON jobs(batch_id);
             CREATE TABLE audit(
               seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
               action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 9);
             CREATE TABLE platform_settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE native_batches(id TEXT PRIMARY KEY, idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL, name TEXT NOT NULL, created_at INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE native_batch_variants(batch_id TEXT NOT NULL, variant_id TEXT NOT NULL, profile_key TEXT NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL, PRIMARY KEY(batch_id, variant_id));
             PRAGMA user_version = 3;",
        )
        .unwrap();
        raw.execute(
            "INSERT INTO printers(id,data) VALUES(?1,?2)",
            params![
                source_printer.id,
                serde_json::to_string(&source_printer).unwrap()
            ],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL)",
            params![
                existing_job.id,
                existing_job.printer_id,
                existing_job.status,
                existing_job.created_at,
                serde_json::to_string(&existing_job).unwrap(),
                b"abc".as_slice(),
                "v3-job-key",
                "v3-job-fp",
                70,
                3
            ],
        )
        .unwrap();
    }

    let upgraded = Store::open(&path).unwrap();
    {
        let c = upgraded.lock().unwrap();
        let version: i32 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let jobs_created_sql: Option<String> = c
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='index' AND name='jobs_created'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap();
        assert!(
            jobs_created_sql.is_some(),
            "jobs_created index must exist after v3 -> v4 upgrade"
        );
        let queue_idx_sql: String = c
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='index' AND name='jobs_queue_order'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            queue_idx_sql.contains("created_at"),
            "jobs_queue_order must include created_at: {queue_idx_sql}"
        );
        let plan_all: Vec<String> = c
            .prepare("EXPLAIN QUERY PLAN SELECT data FROM jobs ORDER BY created_at DESC, rowid DESC LIMIT 20 OFFSET 0")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan_all.iter().any(|line| line.contains("jobs_created"))
                && !plan_all.iter().any(|line| line.contains("TEMP B-TREE")),
            "expected jobs_created index without temp sort: {plan_all:?}"
        );
    }
    let loaded = upgraded.job(&existing_job.id).unwrap().unwrap();
    assert_eq!(loaded.name, "v3-existing-job");
    assert_eq!(loaded.queue_order, 3);
    let snap = upgraded.overview_snapshot().unwrap();
    assert_eq!(snap.printers.len(), 1);
    assert_eq!(snap.recent_jobs.len(), 1);
    assert_eq!(snap.counts["queued"], 1);
}
