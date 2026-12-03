use super::*;
use crate::{
    model::{Printer, PrinterInput},
    print_profiles,
    print_settings::{NativeJob, PrintMode, PrintSettings},
    scheduling,
};
use std::{
    path::Path,
    sync::{Arc, Barrier},
};

fn setup() -> (Store, Printer, Printer) {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let a = printer(&store, "tcp://127.0.0.1:19101");
    let b = printer(&store, "tcp://127.0.0.1:19102");
    (store, a, b)
}
fn printer(store: &Store, endpoint: &str) -> Printer {
    let p = store
        .add_printer(PrinterInput {
            name: "Synthetic queue printer".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: "Test only".into(),
            adapter: "brother_raster".into(),
            endpoint: endpoint.into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "ready",
            Some(capabilities()),
            None,
        )
        .unwrap();
    store.printer(&p.id).unwrap().unwrap()
}
fn capabilities() -> Value {
    json!({"model_code":112,"media_width_mm":12,"media_type":1,"error_1":0,"error_2":0,
        "state_type":0,"phase_type":0,"extended_error":0,"country_code":48,"battery_level":4,
        "media_width_code":12,"media_length_mm":0,"mode":0,"phase_number":0,"notification_number":0,
        "tape_color":1,"text_color":8,"raw_status_hex":"synthetic-queue-frame"})
}
fn packed_brother_12mm_png() -> Vec<u8> {
    let mut img = image::GrayImage::from_pixel(80, 150, image::Luma([255]));
    img.put_pixel(0, 0, image::Luma([0]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(img)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    crate::native_payload::pack(&[png.into_inner()]).unwrap()
}

fn job(p: &Printer, name: &str, priority: u8) -> Job {
    Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: p.id.clone(),
        name: name.into(),
        document_format: crate::native_payload::MIME.into(),
        copies: 1,
        status: "queued".into(),
        created_at: now(),
        updated_at: now(),
        remote_job_id: None,
        detail: None,
        payload_sha256: "synthetic-hash".into(),
        payload_bytes: 3,
        target_fingerprint: p.config.target_fingerprint(),
        recovery: None,
        native: Some(NativeJob {
            settings: PrintSettings {
                mode: PrintMode::Standard,
                expected_media_type: Some(1),
                ..Default::default()
            },
            source_pages: 1,
            output_pages: 1,
            codec_version: 1,
            media_signature: print_profiles::media_signature(p).unwrap(),
            assignment: None,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        priority,
        queue_order: 0,
        batch_id: None,
    }
}
fn enqueue(store: &Store, p: &Printer, name: &str, priority: u8) -> Job {
    store
        .enqueue(job(p, name, priority), b"png", name, name)
        .unwrap()
        .unwrap()
        .0
}
fn ids(store: &Store) -> Vec<String> {
    store
        .queue(&Page {
            limit: Some(200),
            ..Default::default()
        })
        .unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn unavailable_printer_keeps_its_backlog_and_recovers_in_the_same_order() {
    let (store, a, b) = setup();
    let first = enqueue(&store, &a, "blocked-highest", 100);
    let second = enqueue(&store, &a, "blocked-next", 80);
    let other = enqueue(&store, &b, "available", 20);
    let fingerprint = a.config.target_fingerprint();
    store
        .probe_result(
            &a.id,
            &fingerprint,
            "offline",
            None,
            Some("fixture offline".into()),
        )
        .unwrap();
    assert_eq!(store.claim().unwrap().unwrap().0.id, other.id);
    for status in ["offline", "busy", "stopped"] {
        store
            .probe_result(&a.id, &fingerprint, status, None, None)
            .unwrap();
        assert!(store.claim().unwrap().is_none());
        assert_eq!(store.job(&first.id).unwrap().unwrap().status, "queued");
        assert_eq!(store.job(&second.id).unwrap().unwrap().status, "queued");
        assert!(!store.printer_has_unsettled_jobs(&a.id).unwrap());
    }
    store
        .probe_result(&a.id, &fingerprint, "ready", Some(capabilities()), None)
        .unwrap();
    assert_eq!(store.claim().unwrap().unwrap().0.id, first.id);
    assert_eq!(store.job(&second.id).unwrap().unwrap().status, "queued");
}

#[test]
fn persisted_priority_and_stable_same_priority_order_drive_claim() {
    let (store, a, b) = setup();
    let first = enqueue(&store, &a, "first", 50);
    let second = enqueue(&store, &a, "second", 50);
    let urgent = enqueue(&store, &b, "urgent", 90);
    assert!(first.queue_order < second.queue_order && second.queue_order < urgent.queue_order);
    assert_eq!(
        ids(&store),
        vec![urgent.id.clone(), first.id.clone(), second.id.clone()]
    );
    assert_eq!(store.claim().unwrap().unwrap().0.id, urgent.id);
    assert_eq!(store.claim().unwrap().unwrap().0.id, first.id);
    assert!(store.claim().unwrap().is_none()); // Both printers are now reserved.
    assert!(store.printer_has_unsettled_jobs(&a.id).unwrap());
    let queued = store.queue_loads().unwrap();
    assert_eq!(queued[&a.id].queued_jobs, 1);
    assert_eq!(queued[&a.id].unsettled_jobs, 1);
}

#[test]
fn reorder_uses_compare_and_swap_and_never_moves_sending_or_changes_payload() {
    let (store, a, b) = setup();
    let first = enqueue(&store, &a, "one", 50);
    let second = enqueue(&store, &a, "two", 50);
    let third = enqueue(&store, &a, "three", 50);
    let urgent = enqueue(&store, &b, "four", 90);
    let revision = store.queue(&Page::default()).unwrap()["revision"]
        .as_i64()
        .unwrap();
    let changed = store
        .move_queued(&third.id, 50, Some(&first.id), revision)
        .unwrap();
    assert_eq!(
        ids(&store),
        vec![
            urgent.id.clone(),
            third.id.clone(),
            first.id.clone(),
            second.id.clone()
        ]
    );
    assert!(store.move_queued(&second.id, 50, None, revision).is_err());
    let current = changed["revision"].as_i64().unwrap();
    assert!(
        store
            .move_queued(&second.id, 50, Some(&urgent.id), current)
            .is_err()
    );
    assert_eq!(store.claim().unwrap().unwrap().0.id, urgent.id);
    let current = store.queue(&Page::default()).unwrap()["revision"]
        .as_i64()
        .unwrap();
    assert!(store.move_queued(&urgent.id, 90, None, current).is_err());
    let changed = store.move_queued(&second.id, 100, None, current).unwrap();
    assert_eq!(changed["job"]["priority"], 100);
    assert_eq!(store.claim().unwrap().unwrap().0.id, second.id);
    assert_eq!(store.job_payload(&second.id).unwrap(), b"png");
}

#[test]
fn queued_transition_invalidates_revision_and_unsettled_query_has_no_page_limit() {
    let (store, a, _) = setup();
    let first = enqueue(&store, &a, "to-cancel", 50);
    let before = store.queue(&Page::default()).unwrap()["revision"]
        .as_i64()
        .unwrap();
    store
        .transition(
            &first.id,
            &["queued"],
            "canceled",
            None,
            "synthetic cancellation",
            "test",
        )
        .unwrap();
    assert!(
        store.queue(&Page::default()).unwrap()["revision"]
            .as_i64()
            .unwrap()
            > before
    );
    for index in 0..101 {
        let j = enqueue(&store, &a, &format!("unsettled-{index}"), 50);
        store
            .transition(
                &j.id,
                &["queued"],
                "submitted",
                Some(index),
                "synthetic accepted",
                "test",
            )
            .unwrap();
    }
    assert!(store.printer_has_unsettled_jobs(&a.id).unwrap());
    assert_eq!(store.queue_loads().unwrap()[&a.id].unsettled_jobs, 101);
    assert!(ids(&store).is_empty());
}

#[test]
fn completed_native_settings_are_atomic_preferences_and_failed_jobs_cannot_replace_them() {
    let (store, a, _) = setup();
    assert!(store.print_preference(&a).unwrap().is_none());
    let mut first = job(&a, "preference-success", 50);
    first.native.as_mut().unwrap().settings.mirror = true;
    let first = store
        .enqueue(first, b"png", "preference-success", "first")
        .unwrap()
        .unwrap()
        .0;
    store.claim().unwrap();
    store
        .transition(
            &first.id,
            &["sending"],
            "completed",
            None,
            "synthetic completion",
            "test",
        )
        .unwrap();
    let (preference, _) = store.print_preference(&a).unwrap().unwrap();
    assert!(preference.settings.mirror);
    assert_eq!(preference.adapter, "brother_raster");
    assert_eq!(preference.model, "PT-P950NW");
    assert_eq!(preference.media_width_mm, Some(12));
    let failed = enqueue(&store, &a, "preference-failed", 50);
    store.claim().unwrap();
    store
        .transition(
            &failed.id,
            &["sending"],
            "failed",
            None,
            "synthetic error",
            "test",
        )
        .unwrap();
    assert!(
        store
            .print_preference(&a)
            .unwrap()
            .unwrap()
            .0
            .settings
            .mirror
    );
    let rollback = enqueue(&store, &a, "preference-rollback", 50);
    store.claim().unwrap();
    store
        .lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER synthetic_preference_failure BEFORE INSERT ON printer_print_preferences
        BEGIN SELECT RAISE(ABORT,'synthetic transaction failure'); END;",
        )
        .unwrap();
    assert!(
        store
            .transition(
                &rollback.id,
                &["sending"],
                "completed",
                None,
                "not committed",
                "test"
            )
            .is_err()
    );
    assert_eq!(store.job(&rollback.id).unwrap().unwrap().status, "sending");
    assert!(
        store
            .print_preference(&a)
            .unwrap()
            .unwrap()
            .0
            .settings
            .mirror
    );
    store
        .transition(
            &rollback.id,
            &["sending"],
            "failed",
            None,
            "cleanup synthetic job",
            "test",
        )
        .unwrap();
    store.delete_printer(&a.id).unwrap();
    assert!(store.print_preference(&a).unwrap().is_none());
}

#[test]
fn concurrent_pool_enqueues_use_live_locked_load_and_preserve_assignment_on_replay() {
    let (store, a, b) = setup();
    let settings = job(&a, "seed", 50).native.unwrap().settings;
    let signature = print_profiles::media_signature(&a).unwrap().unwrap();
    let plan = scheduling::evaluate(scheduling::EvaluationInput {
        reference: &a,
        settings: &settings,
        confirmed_signature: &signature,
        printers: &[a.clone(), b.clone()],
        loads: &BTreeMap::new(),
        frozen: None,
        strategy: scheduling::SchedulingStrategy::ModelAndMedia,
        at: now(),
    })
    .unwrap();
    assert_eq!(plan.targets.len(), 2);
    let valid_payload = packed_brother_12mm_png();
    let barrier = Arc::new(Barrier::new(3));
    let mut handles = Vec::new();
    for index in 0..2 {
        let db = store.clone();
        let base = a.clone();
        let targets = plan.targets.clone();
        let gate = barrier.clone();
        let payload = valid_payload.clone();
        handles.push(std::thread::spawn(move || {
            gate.wait();
            let name = format!("pool-{index}");
            db.enqueue_native_pool(
                job(&base, &name, 50),
                &payload,
                &name,
                &name,
                &targets,
                scheduling::SchedulingStrategy::ModelAndMedia,
            )
            .unwrap()
            .unwrap()
        }));
    }
    barrier.wait();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_ne!(results[0].job.printer_id, results[1].job.printer_id);
    for result in &results {
        let native = result.job.native.as_ref().unwrap();
        let assignment = native.assignment.as_ref().unwrap();
        assert_eq!(assignment["selected_printer_id"], result.job.printer_id);
        assert_eq!(assignment["scheduling_strategy"], "model_and_media");
        assert_eq!(
            assignment["authorized_targets"].as_array().unwrap().len(),
            2
        );
        assert_eq!(
            result.job.target_fingerprint,
            store
                .printer(&result.job.printer_id)
                .unwrap()
                .unwrap()
                .config
                .target_fingerprint()
        );
    }
    let mut changed = capabilities();
    changed["tape_color"] = json!(6);
    store
        .probe_result(
            &a.id,
            &a.config.target_fingerprint(),
            "ready",
            Some(changed),
            None,
        )
        .unwrap();
    let replay = store
        .enqueue_native_pool(
            job(&a, "pool-0", 50),
            &valid_payload,
            "pool-0",
            "pool-0",
            &plan.targets,
            scheduling::SchedulingStrategy::ModelAndMedia,
        )
        .unwrap()
        .unwrap();
    assert!(!replay.created);
    assert!(replay.scheduling.is_none());
    assert_eq!(replay.job.id, results[0].job.id);
    assert!(
        store
            .enqueue_native_pool(
                job(&a, "new-pool", 50),
                &valid_payload,
                "new-pool",
                "new-pool",
                &plan.targets,
                scheduling::SchedulingStrategy::ModelAndMedia,
            )
            .is_err()
    );
    assert_eq!(store.jobs(&Page::default()).unwrap()["total"], 2);
}

#[test]
fn loose_pool_enqueue_rechecks_under_lock_and_freezes_selected_peer_media() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let p950 = printer(&store, "tcp://127.0.0.1:19201");
    let p900 = store
        .add_printer(PrinterInput {
            name: "Peer P900W".into(),
            manufacturer: "Brother".into(),
            model: "PT-P900W".into(),
            location: "Test only".into(),
            adapter: "brother_raster".into(),
            endpoint: "tcp://127.0.0.1:19202".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    let mut peer_cap = capabilities();
    peer_cap["model_code"] = json!(0x6F);
    peer_cap["media_type"] = json!(3); // non-laminated
    peer_cap["tape_color"] = json!(32); // matte white
    store
        .probe_result(
            &p900.id,
            &p900.config.target_fingerprint(),
            "ready",
            Some(peer_cap.clone()),
            None,
        )
        .unwrap();
    let p900 = store.printer(&p900.id).unwrap().unwrap();
    // Load p950 with one queued job so pool selects p900.
    enqueue(&store, &p950, "busy-p950", 50);

    let settings = job(&p950, "seed", 50).native.unwrap().settings;
    let signature = print_profiles::media_signature(&p950).unwrap().unwrap();
    let plan = scheduling::evaluate(scheduling::EvaluationInput {
        reference: &p950,
        settings: &settings,
        confirmed_signature: &signature,
        printers: &[p950.clone(), p900.clone()],
        loads: &store.queue_loads().unwrap(),
        frozen: None,
        strategy: scheduling::SchedulingStrategy::WidthAndColor,
        at: now(),
    })
    .unwrap();
    assert_eq!(plan.targets.len(), 2);
    assert_eq!(plan.selected_printer_id.as_deref(), Some(p900.id.as_str()));

    let valid_payload = packed_brother_12mm_png();
    let enqueued = store
        .enqueue_native_pool(
            job(&p950, "loose-pool-job", 50),
            &valid_payload,
            "loose-pool-key",
            "loose-pool-fp",
            &plan.targets,
            scheduling::SchedulingStrategy::WidthAndColor,
        )
        .unwrap()
        .unwrap();
    assert_eq!(enqueued.job.printer_id, p900.id);
    assert_eq!(
        enqueued.job.target_fingerprint,
        p900.config.target_fingerprint()
    );
    let native = enqueued.job.native.as_ref().unwrap();
    assert_eq!(
        native.media_signature,
        print_profiles::media_signature(&p900).unwrap()
    );
    assert_eq!(native.settings.expected_media_type, Some(3));
    assert_eq!(
        native.assignment.as_ref().unwrap()["scheduling_strategy"],
        "width_and_color"
    );

    // Submitting the same targets with strict strategy fails under lock.
    assert!(
        store
            .enqueue_native_pool(
                job(&p950, "strict-reject", 50),
                &valid_payload,
                "strict-reject-key",
                "strict-reject-fp",
                &[plan
                    .targets
                    .iter()
                    .find(|t| t.printer_id == p900.id)
                    .unwrap()
                    .clone()],
                scheduling::SchedulingStrategy::ModelAndMedia,
            )
            .is_err()
    );
}

#[test]
fn legacy_database_migration_preserves_fifo_and_queue_order_survives_reopen() {
    let (source, a, _) = setup();
    let path = Path::new("work/tests").join(format!("queue-migration-{}.db", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let c = Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE printers(id TEXT PRIMARY KEY,data TEXT NOT NULL);
        CREATE TABLE jobs(id TEXT PRIMARY KEY,printer_id TEXT NOT NULL,status TEXT NOT NULL,created_at INTEGER NOT NULL,
        data TEXT NOT NULL,payload BLOB NOT NULL,idem TEXT UNIQUE NOT NULL,fingerprint TEXT NOT NULL);").unwrap();
    c.execute(
        "INSERT INTO printers(id,data) VALUES(?1,?2)",
        params![a.id, serde_json::to_string(&a).unwrap()],
    )
    .unwrap();
    let mut later = job(&a, "legacy-later", 50);
    later.created_at = 20;
    let mut earlier = job(&a, "legacy-earlier", 50);
    earlier.created_at = 10;
    for item in [&later, &earlier] {
        let mut old = serde_json::to_value(item).unwrap();
        old.as_object_mut().unwrap().remove("priority");
        old.as_object_mut().unwrap().remove("queue_order");
        c.execute(
            "INSERT INTO jobs VALUES(?1,?2,'queued',?3,?4,?5,?6,?7)",
            params![
                item.id,
                item.printer_id,
                item.created_at,
                old.to_string(),
                b"png".as_slice(),
                item.name,
                item.name
            ],
        )
        .unwrap();
    }
    drop(c);
    let db = Store::open(&path).unwrap();
    assert_eq!(ids(&db), vec![earlier.id.clone(), later.id.clone()]);
    let version = db.queue(&Page::default()).unwrap()["revision"]
        .as_i64()
        .unwrap();
    db.move_queued(&later.id, 80, None, version).unwrap();
    let saved = db.job(&later.id).unwrap().unwrap();
    drop(db);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(ids(&reopened), vec![later.id.clone(), earlier.id]);
    let restored = reopened.job(&later.id).unwrap().unwrap();
    assert_eq!(restored.priority, 80);
    assert_eq!(restored.queue_order, saved.queue_order);
    drop(source); // Synthetic fixture retained in ignored work/tests, not deleted.
}

fn holds(store: &Store) -> Vec<(String, String, u64)> {
    store.queue(&Page::default()).unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["name"].as_str().unwrap().to_owned(),
                item["hold"]["code"].as_str().unwrap().to_owned(),
                item["hold"]["ahead"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn queue_reports_why_each_job_waits_and_agrees_with_claim() {
    let (store, a, b) = setup();
    let first = enqueue(&store, &a, "a-first", 50);
    enqueue(&store, &a, "a-second", 50);
    enqueue(&store, &b, "b-only", 10);
    let row = |name: &str, code: &str, ahead| (name.to_owned(), code.to_owned(), ahead);
    assert_eq!(
        holds(&store),
        [
            row("a-first", "ready", 0),
            row("a-second", "ready", 1),
            row("b-only", "ready", 0)
        ]
    );
    let fingerprint = a.config.target_fingerprint();
    // Every state that keeps `claim` away from printer A is named, and B stays claimable.
    for (status, code) in [
        ("offline", "printer_offline"),
        ("stopped", "printer_stopped"),
        ("busy", "printer_busy"),
        ("unknown", "status_unknown"),
    ] {
        store
            .probe_result(&a.id, &fingerprint, status, None, None)
            .unwrap();
        let rows = holds(&store);
        assert_eq!(rows[0], row("a-first", code, 0), "{status}");
        assert_eq!(rows[1], row("a-second", code, 1), "{status}");
        assert_eq!(rows[2], row("b-only", "ready", 0));
    }
    assert_eq!(store.claim().unwrap().unwrap().0.name, "b-only");
    assert!(store.claim().unwrap().is_none());
    store
        .probe_result(&a.id, &fingerprint, "ready", Some(capabilities()), None)
        .unwrap();
    let mut disabled = a.config.clone();
    disabled.enabled = false;
    store.replace_printer(&a.id, disabled).unwrap();
    assert_eq!(holds(&store)[0], row("a-first", "printer_disabled", 0));
    assert!(store.claim().unwrap().is_none());
    store.replace_printer(&a.id, a.config.clone()).unwrap();
    assert_eq!(holds(&store)[0], row("a-first", "ready", 0));
    // A sent job whose result is open blocks the rest of that printer and is named as the cause.
    assert_eq!(store.claim().unwrap().unwrap().0.id, first.id);
    store
        .transition(
            &first.id,
            &["sending"],
            "needs_review",
            None,
            "fixture",
            "test.fixture",
        )
        .unwrap();
    let queue = store.queue(&Page::default()).unwrap();
    let hold = &queue["items"][0]["hold"];
    assert_eq!(queue["items"][0]["name"], "a-second");
    assert_eq!(hold["code"], "unsettled_job");
    assert_eq!(hold["ahead"], 0);
    assert_eq!(hold["job"]["id"], first.id.as_str());
    assert_eq!(hold["job"]["status"], "needs_review");
    assert!(store.claim().unwrap().is_none());
}
