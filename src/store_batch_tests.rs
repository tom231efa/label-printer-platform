use super::Store;
use crate::{
    model::{Job, Printer, PrinterInput, digest_hex, now},
    native_payload,
    native_pool::ValidatedVariant,
    print_profiles,
    print_settings::{NativeJob, PrintMode, PrintSettings},
    scheduling::{self, SchedulingStrategy, Target},
    store::SplitEnqueueRequest,
};
use serde_json::json;
use std::path::Path;

fn brother_capabilities() -> serde_json::Value {
    json!({
        "model_code": 112, "media_width_mm": 12, "media_type": 1, "error_1": 0, "error_2": 0,
        "state_type": 0, "phase_type": 0, "extended_error": 0, "country_code": 48, "battery_level": 4,
        "media_width_code": 12, "media_length_mm": 0, "mode": 0, "phase_number": 0, "notification_number": 0,
        "tape_color": 1, "text_color": 8, "raw_status_hex": "synthetic-frame"
    })
}

fn solid_png(width: u32, height: u32) -> Vec<u8> {
    let mut img = image::GrayImage::from_pixel(width, height, image::Luma([255]));
    img.put_pixel(0, 0, image::Luma([0]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn make_native_job(p: &Printer, name: &str, pages: usize) -> Job {
    let settings = PrintSettings {
        mode: PrintMode::Standard,
        ..Default::default()
    };
    Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: p.id.clone(),
        name: name.into(),
        document_format: native_payload::MIME.into(),
        copies: 1,
        status: "queued".into(),
        created_at: now(),
        updated_at: now(),
        remote_job_id: None,
        detail: None,
        payload_sha256: digest_hex(b"png"),
        payload_bytes: 3,
        target_fingerprint: p.config.target_fingerprint(),
        recovery: None,
        native: Some(NativeJob {
            settings,
            source_pages: pages,
            output_pages: pages,
            codec_version: 1,
            media_signature: print_profiles::media_signature(p).unwrap(),
            assignment: None,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        priority: 50,
        queue_order: 0,
        batch_id: None,
    }
}

#[test]
fn multi_variant_single_pool_persists_only_selected_variant_and_split_rolls_back_atomically() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let brother = store
        .add_printer(PrinterInput {
            name: "Brother P950".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: "Test only".into(),
            adapter: "brother_raster".into(),
            endpoint: "tcp://127.0.0.1:19401".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    store
        .probe_result(
            &brother.id,
            &brother.config.target_fingerprint(),
            "ready",
            Some(brother_capabilities()),
            None,
        )
        .unwrap();
    let brother = store.printer(&brother.id).unwrap().unwrap();

    let epson = store
        .add_printer(PrinterInput {
            name: "Epson LW-Z5000".into(),
            manufacturer: "Epson".into(),
            model: "LW-Z5000".into(),
            location: "Test only".into(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.1:19402".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    let epson_cap = json!({
        "model": "LW-Z5000", "media_width_mm": 12, "media_width_code": 3,
        "media_type": 0, "media_type_name": "Normal", "status": 0, "error": 0,
        "error_remain": 0, "completed_pages": 0, "printing_page": 0, "job_id": 0,
        "tape_color": 9, "ribbon_color": 0, "is_big_roll": false,
        "receive_buffer_bytes": 0, "warning_code": 0,
        "raw_fields": {"TO":0,"TS":0,"T8S":9,"T8O":0,"T8T":0,"T8B":0,"TWS":0,"BR":0},
        "warnings": []
    });
    store
        .probe_result(
            &epson.id,
            &epson.config.target_fingerprint(),
            "ready",
            Some(epson_cap),
            None,
        )
        .unwrap();
    let epson = store.printer(&epson.id).unwrap().unwrap();

    // Queue a load job on Brother so non-split pool selects Epson.
    store
        .enqueue(
            make_native_job(&brother, "brother-load", 2),
            b"png",
            "brother-load-001",
            "fp-load",
        )
        .unwrap()
        .unwrap();

    let b_pages = vec![solid_png(57, 150), solid_png(57, 150)];
    let e_pages = vec![solid_png(60, 120), solid_png(60, 120)];
    let b_payload = native_payload::pack(&b_pages).unwrap();
    let e_payload = native_payload::pack(&e_pages).unwrap();
    let b_settings = PrintSettings {
        mode: PrintMode::Standard,
        ..Default::default()
    };
    let e_settings = PrintSettings {
        mode: PrintMode::Fast,
        density: Some(0),
        ..Default::default()
    };
    let b_profile = print_profiles::profile(&brother, &b_settings).unwrap();
    let e_profile = print_profiles::profile(&epson, &e_settings).unwrap();
    let e_variant = ValidatedVariant {
        variant_id: "v1".into(),
        representative_printer_id: epson.id.clone(),
        profile_key: scheduling::profile_key(&e_profile),
        profile: e_profile.clone(),
        settings: e_settings.clone(),
        pages: e_pages.clone(),
        page_dims: vec![(60, 120), (60, 120)],
        effective_previews: None,
        payload: e_payload.clone(),
        output_order: vec![0, 1],
        cut_after: vec![true, true],
        half_cut_after: vec![Some(false), Some(false)],
        leading_pad_dots: vec![0, 0],
        pre_print_cut_before: vec![true, false],
        encoded_bytes: 0,
        warnings: vec![],
    };
    let targets = vec![
        Target {
            printer_id: brother.id.clone(),
            target_fingerprint: brother.config.target_fingerprint(),
            media_signature: print_profiles::media_signature(&brother).unwrap().unwrap(),
            variant_id: Some("primary".into()),
        },
        Target {
            printer_id: epson.id.clone(),
            target_fingerprint: epson.config.target_fingerprint(),
            media_signature: print_profiles::media_signature(&epson).unwrap().unwrap(),
            variant_id: Some("v1".into()),
        },
    ];
    let tpl = make_native_job(&brother, "single-variant-pick", 2);

    let single = store
        .enqueue_native_pool_split(SplitEnqueueRequest {
            job_template: tpl.clone(),
            primary_pages: b_pages.clone(),
            primary_payload: b_payload.clone(),
            primary_profile: b_profile.clone(),
            variants: vec![e_variant.clone()],
            idempotency_key: "single-var-001".into(),
            fingerprint: "fp-single-var-001".into(),
            targets: targets.clone(),
            strategy: SchedulingStrategy::WidthAndColor,
            split: false,
            expected_plan_fingerprint: None,
        })
        .unwrap()
        .unwrap();
    assert_eq!(single.jobs.len(), 1);
    assert!(single.batch.is_none());
    let picked = &single.jobs[0];
    assert_eq!(picked.printer_id, epson.id);
    assert_eq!(
        picked.native.as_ref().unwrap().settings.mode,
        PrintMode::Fast
    );
    assert_eq!(
        store.job_payload(&picked.id).unwrap(),
        e_payload,
        "must persist ONLY the selected printer's variant payload"
    );
    let (batch_rows, var_rows): (i64, i64) = {
        let c = store.lock().unwrap();
        (
            c.query_row("SELECT COUNT(*) FROM native_batches", [], |r| r.get(0))
                .unwrap(),
            c.query_row("SELECT COUNT(*) FROM native_batch_variants", [], |r| {
                r.get(0)
            })
            .unwrap(),
        )
    };
    assert_eq!((batch_rows, var_rows), (0, 0));

    // Atomic rollback test: trigger an abort on the 2nd segment insert in a split batch.
    let jobs_before: i64 = store
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0))
        .unwrap();
    store
        .lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER abort_second_segment BEFORE INSERT ON jobs
             WHEN NEW.idem LIKE 'atomic-rollback-001#seg-1'
             BEGIN SELECT RAISE(ABORT, 'synthetic segment failure'); END;",
        )
        .unwrap();
    let err = store
        .enqueue_native_pool_split(SplitEnqueueRequest {
            job_template: tpl,
            primary_pages: b_pages,
            primary_payload: b_payload,
            primary_profile: b_profile,
            variants: vec![e_variant],
            idempotency_key: "atomic-rollback-001".into(),
            fingerprint: "fp-atomic-rollback-001".into(),
            targets,
            strategy: SchedulingStrategy::WidthAndColor,
            split: true,
            expected_plan_fingerprint: None,
        })
        .unwrap_err();
    assert!(err.to_string().contains("synthetic segment failure"));
    let c = store.lock().unwrap();
    let jobs_after: i64 = c
        .query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0))
        .unwrap();
    let batches_after: i64 = c
        .query_row("SELECT COUNT(*) FROM native_batches", [], |r| r.get(0))
        .unwrap();
    let vars_after: i64 = c
        .query_row("SELECT COUNT(*) FROM native_batch_variants", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(jobs_after, jobs_before);
    assert_eq!(batches_after, 0);
    assert_eq!(vars_after, 0);
}

#[test]
fn recovery_uses_oldest_queued_at_tie_break_and_legacy_fallback_only_when_unrecorded() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let cfg = crate::config::Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: "test-token".into(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: vec![crate::config::PortRange::range(1024, 65535)],
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    };
    let add_ready = |name: &str, port: u16| {
        let p = store
            .add_printer(PrinterInput {
                name: name.into(),
                manufacturer: "Brother".into(),
                model: "PT-P950NW".into(),
                location: "Test".into(),
                adapter: "brother_raster".into(),
                endpoint: format!("tcp://127.0.0.1:{port}"),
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
                Some(brother_capabilities()),
                None,
            )
            .unwrap();
        store.printer(&p.id).unwrap().unwrap()
    };
    let orig_p = add_ready("Orig", 19411);
    let mut peers = [add_ready("Peer-A", 19412), add_ready("Peer-B", 19413)];
    peers.sort_by(|a, b| a.id.cmp(&b.id));
    // Give the lexicographically LARGER id an OLDER queued job so oldest_queued_at decides over id.
    let [peer_small_id, peer_large_id] = peers;

    let page = solid_png(57, 150);
    let payload = native_payload::pack(&[page.clone(), page]).unwrap();
    let mut orig_job = make_native_job(&orig_p, "legacy-orig", 2);
    orig_job.status = "needs_review".into();
    orig_job.payload_sha256 = digest_hex(&payload);
    orig_job.payload_bytes = payload.len();
    orig_job.native.as_mut().unwrap().confirmed_pages = Some(0);
    let orig_id = orig_job.id.clone();

    let mut q_newer = make_native_job(&peer_small_id, "newer", 2);
    q_newer.created_at = 2000;
    let mut q_older = make_native_job(&peer_large_id, "older", 2);
    q_older.created_at = 1000;
    {
        let c = store.lock().unwrap();
        super::queue::insert_queued_job(&c, q_newer, &payload, "tie-newer-k", "tie-newer-fp")
            .unwrap();
        super::queue::insert_queued_job(&c, q_older, &payload, "tie-older-k", "tie-older-fp")
            .unwrap();
        c.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,50,1,NULL)",
            rusqlite::params![
                orig_job.id,
                orig_job.printer_id,
                orig_job.status,
                orig_job.created_at,
                serde_json::to_string(&orig_job).unwrap(),
                payload,
                "legacy-orig-k",
                "legacy-orig-fp"
            ],
        )
        .unwrap();
    }

    // Legacy row with assignment=None falls back to current global default.
    store
        .set_scheduling_strategy(SchedulingStrategy::WidthAndColor)
        .unwrap();
    let opts = store
        .recovery_options(&orig_id, None, &cfg)
        .unwrap()
        .unwrap();
    assert_eq!(opts.strategy, SchedulingStrategy::WidthAndColor);
    assert_eq!(opts.candidates[0].printer_id, peer_large_id.id);
    assert_eq!(opts.candidates[1].printer_id, peer_small_id.id);

    // auto_assign picks peer_large_id (older queued job, matching dispatch ranking).
    let outcome = store
        .recover_job(
            &orig_id,
            crate::store::RecoverRequest {
                action: "switch_printer".into(),
                auto_assign: true,
                resume_from_page: Some(1),
                confirmed_pages: Some(0),
                target_printer_id: None,
                target_fingerprint: None,
                media_signature: None,
                note: None,
                idempotency_key: "tie-auto-exec-1".into(),
                confirm_cut_changes: false,
            },
            &cfg,
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        outcome.continuation_job.as_ref().unwrap().printer_id,
        peer_large_id.id
    );
    assert_eq!(
        outcome.target_printer_name.as_deref(),
        Some(peer_large_id.config.name.as_str())
    );
}

#[test]
fn v4_database_migrates_to_v5_and_keeps_existing_static_batches_readable() {
    let dir = std::env::temp_dir().join(format!("lpp-v4-mig-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("store.sqlite");

    // Seed an exact schema v4 database (without mode/state/allocation on native_batches).
    {
        let c = rusqlite::Connection::open(&db_path).unwrap();
        c.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 50, queue_order INTEGER NOT NULL DEFAULT 0,
               batch_id TEXT);
             CREATE TABLE audit(
               seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
               action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TABLE editor_resources(
               id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, data TEXT NOT NULL,
               summary TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE print_batches(id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, job_ids TEXT NOT NULL);
             CREATE TABLE editor_drafts(
               id TEXT PRIMARY KEY, name TEXT NOT NULL, snapshot TEXT NOT NULL, summary TEXT NOT NULL,
               revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE platform_settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 2);
             CREATE TABLE printer_print_preferences(
               printer_id TEXT PRIMARY KEY, data TEXT NOT NULL, job_id TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE native_batches(
               id TEXT PRIMARY KEY, idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               name TEXT NOT NULL, created_at INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE native_batch_variants(
               batch_id TEXT NOT NULL, variant_id TEXT NOT NULL, profile_key TEXT NOT NULL,
               data TEXT NOT NULL, payload BLOB NOT NULL, PRIMARY KEY(batch_id, variant_id));
             PRAGMA user_version = 4;",
        )
        .unwrap();

        let p1 = Printer {
            id: "p1".into(),
            config: PrinterInput {
                name: "V4 Brother".into(),
                manufacturer: "Brother".into(),
                model: "PT-P950NW".into(),
                location: "Lab".into(),
                adapter: "brother_raster".into(),
                endpoint: "tcp://127.0.0.1:19491".into(),
                web_url: None,
                media_width_mm: Some(12),
                enabled: true,
            },
            capabilities: brother_capabilities(),
            status: "ready".into(),
            last_seen: Some(now()),
            last_error: None,
            created_at: 1000,
        };
        c.execute(
            "INSERT INTO printers(id, data) VALUES(?1, ?2)",
            rusqlite::params![p1.id, serde_json::to_string(&p1).unwrap()],
        )
        .unwrap();

        let mut j1 = make_native_job(&p1, "Legacy split (1-2)", 2);
        j1.id = "v4-job-1".into();
        j1.status = "completed".into();
        j1.batch_id = Some("v4-batch-1".into());
        j1.native.as_mut().unwrap().batch = Some(crate::print_settings::BatchSegment {
            batch_id: "v4-batch-1".into(),
            segment_index: 0,
            total_segments: 2,
            page_start: 1,
            page_end: 2,
            batch_total_pages: 4,
        });
        let mut j2 = make_native_job(&p1, "Legacy split (3-4)", 2);
        j2.id = "v4-job-2".into();
        j2.status = "queued".into();
        j2.batch_id = Some("v4-batch-1".into());
        j2.native.as_mut().unwrap().batch = Some(crate::print_settings::BatchSegment {
            batch_id: "v4-batch-1".into(),
            segment_index: 1,
            total_segments: 2,
            page_start: 3,
            page_end: 4,
            batch_total_pages: 4,
        });
        for (i, j) in [&j1, &j2].iter().enumerate() {
            c.execute(
                "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,50,?9,?10)",
                rusqlite::params![
                    j.id, j.printer_id, j.status, j.created_at,
                    serde_json::to_string(j).unwrap(), b"png".as_slice(),
                    format!("v4-idem#seg-{i}"), "v4-fp", (i + 1) as i64, j.batch_id
                ],
            )
            .unwrap();
        }
        let meta = json!({
            "id": "v4-batch-1", "name": "Legacy split", "strategy": "model_and_media",
            "reference_printer_id": "p1", "total_pages": 4, "source_pages": 4, "copies": 1,
            "output_order": [0, 1, 2, 3], "split": true, "job_ids": ["v4-job-1", "v4-job-2"],
            "created_at": 1000
        });
        c.execute(
            "INSERT INTO native_batches(id,idem,fingerprint,name,created_at,data) VALUES(?1,?2,?3,?4,?5,?6)",
            rusqlite::params!["v4-batch-1", "v4-idem", "v4-fp", "Legacy split", 1000, meta.to_string()],
        )
        .unwrap();
        // v4 variant JSON has no `profile` field.
        let v_meta = json!({
            "variant_id": "primary", "representative_printer_id": "p1",
            "profile_key": "brother_raster|360|360|150|28|57|14173",
            "adapter": "brother_raster", "settings": PrintSettings::default(), "source_pages": 4
        });
        c.execute(
            "INSERT INTO native_batch_variants(batch_id,variant_id,profile_key,data,payload) VALUES(?1,?2,?3,?4,?5)",
            rusqlite::params!["v4-batch-1", "primary", "brother_raster|360|360|150|28|57|14173", v_meta.to_string(), b"png".as_slice()],
        )
        .unwrap();
    }

    let store = Store::open(&db_path).unwrap();
    let version: i32 = store
        .lock()
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, super::SCHEMA_VERSION);
    assert!(version >= 5);

    let (mode, state, alloc): (String, String, Option<String>) = store
        .lock()
        .unwrap()
        .query_row(
            "SELECT mode, state, allocation FROM native_batches WHERE id='v4-batch-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(mode, "static_split");
    assert_eq!(state, "settled");
    assert!(alloc.is_none());

    let (summary, jobs) = store.batch_detail("v4-batch-1").unwrap().unwrap();
    assert!(!summary.dynamic);
    assert_eq!(summary.total_pages, 4);
    assert_eq!(summary.completed_pages, 2);
    assert_eq!(summary.unassigned_pages, 0);
    assert_eq!(jobs.len(), 2);

    // Migrated variants deserialize cleanly even without `profile`.
    let variants =
        super::batch::load_batch_variants_meta(&store.lock().unwrap(), "v4-batch-1").unwrap();
    assert_eq!(variants.len(), 1);
    assert!(variants[0].profile.is_none());

    // Replay of migrated v4 batch still works.
    let replayed = store.idempotent_split("v4-idem", "v4-fp").unwrap().unwrap();
    assert!(!replayed.created);
    assert_eq!(replayed.jobs.len(), 2);

    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stored_rows_with_legacy_stock_fields_load_and_schedule_cleanly() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let p = store
        .add_printer(PrinterInput {
            name: "Legacy Stock Printer".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: "".into(),
            adapter: "brother_raster".into(),
            endpoint: "tcp://127.0.0.1:19421".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    let mut cap = brother_capabilities();
    cap["operator_stock"] = json!({
        "revision": "legacy-rev-1",
        "anchor": "legacy-anchor",
        "identity": { "sku": "TZe-HW31", "pattern": "stars", "preprinted": true },
        "confirmed_at": 1000
    });
    store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "ready",
            Some(cap),
            None,
        )
        .unwrap();
    let p = store.printer(&p.id).unwrap().unwrap();
    assert!(p.capabilities.get("operator_stock").is_some());
    let sig = print_profiles::media_signature(&p).unwrap().unwrap();
    let png = solid_png(57, 150);
    let packed = native_payload::pack(&[png]).unwrap();
    let settings = PrintSettings {
        mode: PrintMode::Standard,
        expected_media_type: Some(1),
        ..Default::default()
    };
    let (_, profile) = print_profiles::resolve(&p, settings.clone()).unwrap();

    // Inject legacy rows directly: a normal native job, a continuation job, and an active
    // dynamic batch allocation, all carrying the removed `required_stock` field.
    let legacy_stock = json!({ "sku": "TZe-HW31", "pattern": "stars", "preprinted": true });
    let mut normal_job = serde_json::to_value(make_native_job(&p, "Legacy Job", 1)).unwrap();
    normal_job["id"] = json!("legacy-job-1");
    normal_job["status"] = json!("completed");
    normal_job["native"]["required_stock"] = legacy_stock.clone();

    let mut cont_job = serde_json::to_value(make_native_job(&p, "Legacy Continuation", 1)).unwrap();
    cont_job["id"] = json!("legacy-cont-1");
    cont_job["status"] = json!("completed");
    cont_job["native"]["required_stock"] = legacy_stock.clone();
    cont_job["native"]["recovery"] = json!({
        "resumed_from_job_id": "legacy-job-1",
        "resumed_from_page": 1,
        "mode": "retry"
    });

    let batch_meta = json!({
        "id": "legacy-dyn-batch",
        "name": "Legacy Dynamic",
        "strategy": "model_and_media",
        "reference_printer_id": p.id,
        "total_pages": 2,
        "source_pages": 1,
        "copies": 2,
        "output_order": [0, 0],
        "split": false,
        "job_ids": [],
        "created_at": now()
    });
    let batch_alloc = json!({
        "priority": 50,
        "reference_snapshot": p,
        "media_signature": sig,
        "required_stock": legacy_stock,
        "targets": [{
            "printer_id": p.id,
            "target_fingerprint": p.config.target_fingerprint(),
            "media_signature": sig
        }],
        "unassigned_ranges": [{ "start": 1, "end": 2 }],
        "next_chunk_index": 0,
        "canceled": false,
        "canceled_pages": 0
    });
    let variant_meta = json!({
        "variant_id": "primary",
        "representative_printer_id": p.id,
        "profile_key": scheduling::profile_key(&profile),
        "adapter": "brother_raster",
        "settings": settings,
        "source_pages": 1,
        "profile": profile
    });
    {
        let c = store.lock().unwrap();
        for (idx, val) in [&normal_job, &cont_job].iter().enumerate() {
            c.execute(
                "INSERT INTO jobs(id,printer_id,status,created_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
                 VALUES(?1,?2,'completed',?3,?4,?5,?6,?7,50,?8,NULL)",
                rusqlite::params![
                    val["id"].as_str().unwrap(),
                    p.id,
                    now(),
                    val.to_string(),
                    packed.as_slice(),
                    format!("legacy-stock-idem-{idx}"),
                    format!("legacy-stock-fp-{idx}"),
                    (idx + 1) as i64
                ],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO native_batches(id,idem,fingerprint,name,created_at,data,mode,state,allocation)
             VALUES('legacy-dyn-batch','legacy-dyn-idem','legacy-dyn-fp','Legacy Dynamic',?1,?2,'dynamic_copies','active',?3)",
            rusqlite::params![now(), batch_meta.to_string(), batch_alloc.to_string()],
        )
        .unwrap();
        c.execute(
            "INSERT INTO native_batch_variants(batch_id,variant_id,profile_key,data,payload)
             VALUES('legacy-dyn-batch','primary',?1,?2,?3)",
            rusqlite::params![
                scheduling::profile_key(&profile),
                variant_meta.to_string(),
                packed.as_slice()
            ],
        )
        .unwrap();
    }

    // Stored printers, jobs, continuation records, and batches all load cleanly.
    assert_eq!(store.printers().unwrap().len(), 1);
    let loaded_normal = store.job("legacy-job-1").unwrap().unwrap();
    assert!(loaded_normal.native.is_some());
    let loaded_cont = store.job("legacy-cont-1").unwrap().unwrap();
    assert_eq!(
        loaded_cont
            .recovery()
            .and_then(|r| r.resumed_from_job_id.as_deref()),
        Some("legacy-job-1")
    );
    let (summary, jobs) = store.batch_detail("legacy-dyn-batch").unwrap().unwrap();
    assert!(summary.dynamic);
    assert_eq!(summary.unassigned_pages, 2);
    assert!(jobs.is_empty());

    // A fresh ready probe overwrites legacy `operator_stock` and schedules the legacy batch.
    store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "ready",
            Some(brother_capabilities()),
            None,
        )
        .unwrap();
    let refreshed = store.printer(&p.id).unwrap().unwrap();
    assert!(refreshed.capabilities.get("operator_stock").is_none());
    let (after_summary, after_jobs) = store.batch_detail("legacy-dyn-batch").unwrap().unwrap();
    assert_eq!(after_summary.unassigned_pages, 0);
    assert_eq!(after_jobs.len(), 1);
    assert_eq!(after_jobs[0].status, "queued");
}
