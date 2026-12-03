//! Tests for configurable, batched, interruptible job-payload and audit retention (schema v6).
use label_printer_platform::{
    AppState,
    config::Config,
    model::{Job, Page, Printer, PrinterInput, digest_hex},
    print_settings::JobRecovery,
    store::{SCHEMA_VERSION, Store},
    worker::{self, RetentionBatchLimits},
};
use rusqlite::{Connection, params};
use serde_json::json;
use std::{path::PathBuf, time::Duration};
use tokio::sync::watch;

const DAY: i64 = 86_400;
const BASE_NOW: i64 = 1_800_000_000;

fn temp_db(tag: &str) -> PathBuf {
    let dir = PathBuf::from("work/tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("retention-{tag}-{}.db", uuid::Uuid::new_v4()))
}

fn state_for(db: PathBuf, payload_days: u32, audit_days: u32) -> AppState {
    AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: db,
        token: "r".repeat(48),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: payload_days,
        audit_retention_days: audit_days,
    })
    .unwrap()
}

fn add_printer(store: &Store) -> Printer {
    store
        .add_printer(PrinterInput {
            name: "保留期测试设备".into(),
            manufacturer: "Test".into(),
            model: "Test".into(),
            location: String::new(),
            adapter: "raw_tcp".into(),
            endpoint: "tcp://192.0.2.10:9100".into(),
            web_url: None,
            media_width_mm: None,
            enabled: true,
        })
        .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn insert_job_row(
    conn: &Connection,
    printer: &Printer,
    name: &str,
    status: &str,
    updated_at: i64,
    payload: &[u8],
    recovery: Option<JobRecovery>,
    batch_id: Option<&str>,
) -> Job {
    let id = uuid::Uuid::new_v4().to_string();
    let job = Job {
        id: id.clone(),
        printer_id: printer.id.clone(),
        name: name.into(),
        document_format: "application/octet-stream".into(),
        copies: 1,
        status: status.into(),
        created_at: updated_at - 60,
        updated_at,
        remote_job_id: None,
        detail: Some(status.into()),
        payload_sha256: digest_hex(payload),
        payload_bytes: payload.len(),
        target_fingerprint: printer.config.target_fingerprint(),
        native: None,
        recovery,
        priority: 50,
        queue_order: 1,
        batch_id: batch_id.map(str::to_owned),
    };
    conn.execute(
        "INSERT INTO jobs(id,printer_id,status,created_at,updated_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,50,1,?10)",
        params![
            job.id,
            job.printer_id,
            job.status,
            job.created_at,
            job.updated_at,
            serde_json::to_string(&job).unwrap(),
            payload,
            format!("idem-{id}"),
            format!("fp-{id}"),
            job.batch_id,
        ],
    )
    .unwrap();
    job
}

#[test]
fn v5_database_upgrades_to_v6_backfills_updated_at_and_uses_retention_indexes() {
    let db_path = temp_db("v5-to-v6");
    let job_id = uuid::Uuid::new_v4().to_string();
    let printer_id = uuid::Uuid::new_v4().to_string();
    let job_updated_at = BASE_NOW - 45 * DAY;
    {
        let raw = Connection::open(&db_path).unwrap();
        raw.execute_batch(
            "CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 50, queue_order INTEGER NOT NULL DEFAULT 0,
               batch_id TEXT);
             CREATE TABLE audit(
               seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
               action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 3);
             CREATE TABLE platform_settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE native_batches(
               id TEXT PRIMARY KEY, idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               name TEXT NOT NULL, created_at INTEGER NOT NULL, data TEXT NOT NULL,
               mode TEXT NOT NULL DEFAULT 'static_split', state TEXT NOT NULL DEFAULT 'settled',
               allocation TEXT);
             CREATE TABLE native_batch_variants(
               batch_id TEXT NOT NULL, variant_id TEXT NOT NULL, profile_key TEXT NOT NULL,
               data TEXT NOT NULL, payload BLOB NOT NULL, PRIMARY KEY(batch_id, variant_id));
             PRAGMA user_version = 5;",
        )
        .unwrap();
        let job_json = json!({
            "id": job_id,
            "printer_id": printer_id,
            "name": "v5-completed",
            "document_format": "application/octet-stream",
            "copies": 1,
            "status": "completed",
            "created_at": job_updated_at - 120,
            "updated_at": job_updated_at,
            "remote_job_id": null,
            "detail": "已完成",
            "payload_sha256": "abc",
            "payload_bytes": 5,
            "target_fingerprint": "tfp",
            "priority": 50,
            "queue_order": 1
        });
        raw.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
             VALUES(?1,?2,'completed',?3,?4,?5,'v5-idem','v5-fp',50,1,NULL)",
            params![
                job_id,
                printer_id,
                job_updated_at - 120,
                job_json.to_string(),
                b"hello".as_slice()
            ],
        )
        .unwrap();
    }

    let store = Store::open(&db_path).unwrap();
    assert_eq!(store.job_payload(&job_id).unwrap(), b"hello");

    let raw = Connection::open(&db_path).unwrap();
    let version: i32 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    let (backfilled_updated_at, pruned_at): (i64, Option<i64>) = raw
        .query_row(
            "SELECT updated_at, payload_pruned_at FROM jobs WHERE id=?1",
            [&job_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(backfilled_updated_at, job_updated_at);
    assert!(pruned_at.is_none());

    // Retention queries must leverage the new indexes instead of scanning full tables.
    let job_plan: Vec<String> = raw
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT id FROM jobs
             WHERE payload_pruned_at IS NULL
               AND status IN ('completed','canceled','failed')
               AND updated_at > 0 AND updated_at <= 1000
             ORDER BY updated_at ASC, rowid ASC LIMIT 50",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        job_plan
            .iter()
            .any(|line| line.contains("jobs_payload_retention")),
        "expected jobs_payload_retention index: {job_plan:?}"
    );
    let audit_plan: Vec<String> = raw
        .prepare("EXPLAIN QUERY PLAN SELECT seq FROM audit WHERE at <= 1000 ORDER BY at ASC, seq ASC LIMIT 500")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        audit_plan.iter().any(|line| line.contains("audit_at")),
        "expected audit_at index: {audit_plan:?}"
    );

    // Upgraded v5 job is eligible for payload pruning once past cutoff.
    let pruned = store
        .prune_expired_job_payloads_batch(BASE_NOW - 30 * DAY, BASE_NOW, 50)
        .unwrap();
    assert_eq!(pruned, 1);
    assert!(store.job_payload(&job_id).unwrap().is_empty());
    let meta = store.job(&job_id).unwrap().unwrap();
    assert_eq!(meta.name, "v5-completed");
    assert_eq!(meta.payload_bytes, 5);
}

#[tokio::test]
async fn retention_prunes_only_expired_finished_handled_jobs_and_preserves_unfinished_and_attention()
 {
    let db_path = temp_db("policy");
    let state = state_for(db_path.clone(), 30, 180);
    let printer = add_printer(&state.store);
    let old_ts = BASE_NOW - 40 * DAY;
    let fresh_ts = BASE_NOW - 5 * DAY;
    let raw = Connection::open(&db_path).unwrap();

    // Eligible expired jobs (payloads must be cleared).
    let old_completed = insert_job_row(
        &raw,
        &printer,
        "old-completed",
        "completed",
        old_ts,
        b"payload-completed",
        None,
        None,
    );
    let old_canceled = insert_job_row(
        &raw,
        &printer,
        "old-canceled",
        "canceled",
        old_ts,
        b"payload-canceled",
        None,
        None,
    );
    let old_handled_failed = insert_job_row(
        &raw,
        &printer,
        "old-handled-failed",
        "failed",
        old_ts,
        b"payload-handled-failed",
        Some(JobRecovery {
            handled_action: Some("abandon".into()),
            handled_at: Some(old_ts),
            ..Default::default()
        }),
        None,
    );
    // Legacy generic failed job whose handled status is stored only in the audit trail.
    let old_legacy_handled = insert_job_row(
        &raw,
        &printer,
        "old-legacy-handled",
        "failed",
        old_ts,
        b"payload-legacy-handled",
        None,
        None,
    );
    raw.execute(
        "INSERT INTO audit(at,action,subject,detail) VALUES(?1,'job.recovery_abandoned',?2,'legacy')",
        params![BASE_NOW - 200 * DAY, old_legacy_handled.id],
    )
    .unwrap();

    // Never-pruned jobs despite being 40 days old: active or awaiting manual handling.
    let protected: Vec<Job> = [
        "queued",
        "sending",
        "submitted",
        "cancel_requested",
        "needs_review",
        "submitted_unconfirmed",
        "failed",
    ]
    .into_iter()
    .map(|status| {
        insert_job_row(
            &raw,
            &printer,
            &format!("old-{status}"),
            status,
            old_ts,
            format!("keep-{status}").as_bytes(),
            None,
            None,
        )
    })
    .collect();

    // Recent finished job (within 30-day retention window) must keep its payload.
    let fresh_completed = insert_job_row(
        &raw,
        &printer,
        "fresh-completed",
        "completed",
        fresh_ts,
        b"payload-fresh",
        None,
        None,
    );

    // Audits: two expired ordinary rows + one fresh row (+ the legacy recovery row above).
    raw.execute(
        "INSERT INTO audit(at,action,subject,detail) VALUES(?1,'job.queued','old-1','expired-1')",
        params![BASE_NOW - 200 * DAY],
    )
    .unwrap();
    raw.execute(
        "INSERT INTO audit(at,action,subject,detail) VALUES(?1,'job.queued','old-2','expired-2')",
        params![BASE_NOW - 190 * DAY],
    )
    .unwrap();
    raw.execute(
        "INSERT INTO audit(at,action,subject,detail) VALUES(?1,'job.queued','fresh-1','recent')",
        params![BASE_NOW - 10 * DAY],
    )
    .unwrap();
    drop(raw);

    let (_stop_tx, mut stop_rx) = watch::channel(false);
    let stats = worker::run_retention_pass_with(
        &state,
        &mut stop_rx,
        BASE_NOW,
        RetentionBatchLimits {
            job_payloads: 2,
            batch_variants: 2,
            audits: 2,
            pause: Duration::ZERO,
        },
    )
    .await
    .unwrap();
    assert!(!stats.interrupted);
    assert_eq!(stats.job_payloads_pruned, 4);
    assert_eq!(stats.batch_variants_pruned, 0);
    assert_eq!(stats.audits_deleted, 2);

    // Pruned jobs keep metadata and idempotency keys while clearing payload bytes.
    for job in [
        &old_completed,
        &old_canceled,
        &old_handled_failed,
        &old_legacy_handled,
    ] {
        assert!(
            state.store.job_payload(&job.id).unwrap().is_empty(),
            "{}",
            job.name
        );
        assert!(state.store.job(&job.id).unwrap().is_some(), "{}", job.name);
        let replay = state
            .store
            .idempotent_job(&format!("idem-{}", job.id), &format!("fp-{}", job.id))
            .unwrap();
        assert!(replay.is_some());
    }
    // Active, attention-required, unhandled failed, and fresh finished jobs keep their payloads.
    for job in &protected {
        assert_eq!(
            state.store.job_payload(&job.id).unwrap(),
            format!("keep-{}", job.status).as_bytes(),
            "protected status {} must never be pruned",
            job.status
        );
    }
    assert_eq!(
        state.store.job_payload(&fresh_completed.id).unwrap(),
        b"payload-fresh"
    );

    // Legacy generic recovery audit survived so attention counts remain exact:
    // needs_review + submitted_unconfirmed + 1 unhandled failed = 3.
    assert_eq!(state.store.counts().unwrap()["attention"], 3);
    let audits = state.store.audits(&Page::default()).unwrap();
    let actions: Vec<&str> = audits["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["action"].as_str())
        .collect();
    assert!(actions.contains(&"retention.pruned"));
    assert!(actions.contains(&"job.recovery_abandoned"));
    assert!(!actions.contains(&"expired-1"));

    // Running a second pass immediately is a no-op and adds no extra audit record.
    let audit_total_before = audits["total"].as_i64().unwrap();
    let second = worker::run_retention_pass_with(
        &state,
        &mut stop_rx,
        BASE_NOW,
        RetentionBatchLimits::default(),
    )
    .await
    .unwrap();
    assert!(!second.any_pruned());
    assert_eq!(
        state.store.audits(&Page::default()).unwrap()["total"].as_i64(),
        Some(audit_total_before)
    );
}

#[tokio::test]
async fn batch_variant_payloads_prune_only_when_settled_and_all_jobs_are_expired_and_handled() {
    let db_path = temp_db("variants");
    let state = state_for(db_path.clone(), 30, 0);
    let printer = add_printer(&state.store);
    let old_ts = BASE_NOW - 45 * DAY;
    let raw = Connection::open(&db_path).unwrap();

    let insert_batch = |id: &str, batch_state: &str| {
        let meta = json!({
            "id": id,
            "name": id,
            "strategy": "model_and_media",
            "reference_printer_id": printer.id,
            "total_pages": 2,
            "source_pages": 1,
            "copies": 2,
            "output_order": [0, 0],
            "split": true,
            "job_ids": [],
            "created_at": old_ts
        });
        raw.execute(
            "INSERT INTO native_batches(id,idem,fingerprint,name,created_at,data,mode,state)
             VALUES(?1,?2,'fp',?1,?3,?4,'dynamic_copies',?5)",
            params![
                id,
                format!("idem-{id}"),
                old_ts,
                meta.to_string(),
                batch_state
            ],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO native_batch_variants(batch_id,variant_id,profile_key,data,payload)
             VALUES(?1,'primary','pk','{}',?2)",
            params![id, format!("variant-{id}").as_bytes()],
        )
        .unwrap();
    };

    // 1. Settled batch with all jobs completed and older than cutoff -> variant pruned.
    insert_batch("b-settled-old", "settled");
    insert_job_row(
        &raw,
        &printer,
        "j1",
        "completed",
        old_ts,
        b"j1",
        None,
        Some("b-settled-old"),
    );

    // 2. Active dynamic batch -> NEVER pruned even when old.
    insert_batch("b-active-old", "active");
    insert_job_row(
        &raw,
        &printer,
        "j2",
        "completed",
        old_ts,
        b"j2",
        None,
        Some("b-active-old"),
    );

    // 3. Settled batch with one unhandled failed job -> NEVER pruned (needed for switch_printer).
    insert_batch("b-needs-recovery", "settled");
    insert_job_row(
        &raw,
        &printer,
        "j3",
        "failed",
        old_ts,
        b"j3",
        None,
        Some("b-needs-recovery"),
    );

    // 4. Settled batch with a recently updated job -> NEVER pruned until newest job expires.
    insert_batch("b-recent-job", "settled");
    insert_job_row(
        &raw,
        &printer,
        "j4",
        "completed",
        BASE_NOW - 5 * DAY,
        b"j4",
        None,
        Some("b-recent-job"),
    );

    let (_tx, mut stop_rx) = watch::channel(false);
    let stats = worker::run_retention_pass_with(
        &state,
        &mut stop_rx,
        BASE_NOW,
        RetentionBatchLimits::default(),
    )
    .await
    .unwrap();
    assert_eq!(stats.batch_variants_pruned, 1);

    let payload_of = |batch_id: &str| -> Vec<u8> {
        raw.query_row(
            "SELECT payload FROM native_batch_variants WHERE batch_id=?1 AND variant_id='primary'",
            [batch_id],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(payload_of("b-settled-old").is_empty());
    assert_eq!(payload_of("b-active-old"), b"variant-b-active-old");
    assert_eq!(payload_of("b-needs-recovery"), b"variant-b-needs-recovery");
    assert_eq!(payload_of("b-recent-job"), b"variant-b-recent-job");
    assert!(state.store.batch_detail("b-settled-old").unwrap().is_some());
}

#[tokio::test]
async fn retention_respects_zero_disable_and_can_be_interrupted_between_batches() {
    let db_path = temp_db("disable-and-interrupt");
    // 1. Both disabled (0): nothing is pruned even when rows are years old.
    let disabled = state_for(db_path.clone(), 0, 0);
    let printer = add_printer(&disabled.store);
    let old_ts = BASE_NOW - 400 * DAY;
    {
        let raw = Connection::open(&db_path).unwrap();
        for i in 0..10 {
            insert_job_row(
                &raw,
                &printer,
                &format!("batch-job-{i}"),
                "completed",
                old_ts + i,
                b"bulk-payload",
                None,
                None,
            );
        }
        raw.execute(
            "INSERT INTO audit(at,action,subject,detail) VALUES(?1,'job.queued','a','old')",
            params![old_ts],
        )
        .unwrap();
    }
    let (_tx0, mut rx0) = watch::channel(false);
    let noop = worker::run_retention_pass_with(
        &disabled,
        &mut rx0,
        BASE_NOW,
        RetentionBatchLimits::default(),
    )
    .await
    .unwrap();
    assert!(!noop.any_pruned());
    drop(disabled);

    // 2. Reopen with retention enabled; stop signal interrupts mid-multi-batch cleanup cleanly.
    let enabled = state_for(db_path.clone(), 30, 180);
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let watch_db = db_path.clone();
    let stopper = tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while tokio::time::Instant::now() < deadline {
            let pruned: i64 = Connection::open(&watch_db)
                .ok()
                .and_then(|c| {
                    c.query_row(
                        "SELECT COUNT(*) FROM jobs WHERE length(payload) = 0",
                        [],
                        |r| r.get(0),
                    )
                    .ok()
                })
                .unwrap_or(0);
            if pruned >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let _ = stop_tx.send(true);
    });
    let partial = worker::run_retention_pass_with(
        &enabled,
        &mut stop_rx,
        BASE_NOW,
        RetentionBatchLimits {
            job_payloads: 2,
            batch_variants: 2,
            audits: 2,
            pause: Duration::from_secs(30),
        },
    )
    .await
    .unwrap();
    stopper.await.unwrap();
    assert!(partial.interrupted, "sweep should stop promptly on signal");
    assert!(
        partial.job_payloads_pruned >= 2 && partial.job_payloads_pruned < 10,
        "expected partial batched progress, got {partial:?}"
    );

    // 3. A subsequent un-interrupted pass finishes the remaining expired payloads and audit row.
    let (_tx2, mut rx2) = watch::channel(false);
    let rest = worker::run_retention_pass_with(
        &enabled,
        &mut rx2,
        BASE_NOW,
        RetentionBatchLimits {
            job_payloads: 3,
            batch_variants: 3,
            audits: 5,
            pause: Duration::ZERO,
        },
    )
    .await
    .unwrap();
    assert!(!rest.interrupted);
    assert_eq!(partial.job_payloads_pruned + rest.job_payloads_pruned, 10);
    assert_eq!(rest.audits_deleted, 1);
}
