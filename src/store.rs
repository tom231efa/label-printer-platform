use crate::model::{Job, Page, Printer, PrinterInput, now, unresolved};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};

pub const SCHEMA_VERSION: i32 = 11;

pub struct OverviewSnapshot {
    pub printers: Vec<Printer>,
    pub loads: std::collections::BTreeMap<String, crate::scheduling::QueueLoad>,
    pub recent_jobs: Vec<Job>,
    pub counts: Value,
    pub scheduling_strategy: crate::scheduling::SchedulingStrategy,
}

#[derive(Clone)]
pub struct Store {
    connection: Arc<Mutex<Connection>>,
    _process_lock: Option<Arc<std::fs::File>>,
}

#[path = "store_batch.rs"]
mod batch;
#[path = "store_dynamic.rs"]
mod dynamic;
#[path = "store_native_fixed.rs"]
mod native_fixed;
#[path = "store_page_records.rs"]
mod page_records;
#[path = "store_queue.rs"]
mod queue;
#[path = "store_recovery.rs"]
mod recovery;
#[path = "store_recovery_exec.rs"]
mod recovery_exec;
#[path = "store_recovery_switch.rs"]
mod recovery_switch;
#[path = "store_retention.rs"]
mod retention;
#[path = "store_search.rs"]
mod search;
pub use batch::{SplitEnqueueRequest, SplitEnqueueResult};
pub use queue::PoolEnqueueResult;
pub(crate) use queue::insert_queued_job;
pub use recovery::{RecoverOutcome, RecoverRequest, RecoveryOptions, validate_recover_request};
pub use retention::{
    DEFAULT_AUDIT_BATCH_SIZE, DEFAULT_EDITOR_ASSET_BATCH_SIZE, DEFAULT_JOB_PAYLOAD_BATCH_SIZE,
    DEFAULT_VARIANT_PAYLOAD_BATCH_SIZE, RetentionStats,
};
pub use search::{AuditQuery, JobsQuery};

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if path.to_str() != Some(":memory:")
            && let Some(parent) = path.parent()
        {
            std::fs::create_dir_all(parent)?;
        }
        // Lock before recovery: a second process must not quarantine a live worker.
        let process_lock = if path.to_str() == Some(":memory:") {
            None
        } else {
            let file = std::fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))?;
            file.try_lock().context("数据库正被另一实例占用")?;
            Some(Arc::new(file))
        };
        let c = Connection::open(path)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        let schema_version: i32 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        anyhow::ensure!(schema_version >= 0, "数据库版本无效（{schema_version}）");
        anyhow::ensure!(
            schema_version <= SCHEMA_VERSION,
            "数据库版本（{schema_version}）过新，请升级程序"
        );
        c.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS jobs(
              id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
              created_at INTEGER NOT NULL, data TEXT NOT NULL, payload BLOB NOT NULL,
              idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS jobs_dispatch ON jobs(status, created_at);
            CREATE INDEX IF NOT EXISTS jobs_created ON jobs(created_at);
            CREATE INDEX IF NOT EXISTS jobs_printer ON jobs(printer_id, status);
            CREATE TABLE IF NOT EXISTS audit(
              seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
              action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS audit_generic_recovery ON audit(subject)
              WHERE action IN ('job.recovery_retry','job.recovery_abandoned');
            CREATE TABLE IF NOT EXISTS editor_resources(
              id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, data TEXT NOT NULL,
              summary TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS editor_kind ON editor_resources(kind,updated_at);
            CREATE TABLE IF NOT EXISTS print_batches(
              id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, job_ids TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS editor_drafts(
              id TEXT PRIMARY KEY,name TEXT NOT NULL,snapshot TEXT NOT NULL,summary TEXT NOT NULL,
              revision INTEGER NOT NULL,updated_at INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS platform_settings(
              key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);",
        )?;
        batch::initialize(&c)?;
        page_records::initialize(&c)?;
        retention::ensure_columns(&c)?;
        queue::initialize(&c, schema_version)?;
        retention::initialize(&c, schema_version)?;
        crate::editor_assets::initialize(&c)?;
        crate::editor_fonts::initialize(&c)?;
        crate::agent::store::initialize(&c, schema_version)?;
        crate::agent::channel_links::initialize(&c, schema_version)?;
        crate::agent::reconcile::initialize_identity_tables(&c)?;
        if schema_version < SCHEMA_VERSION {
            c.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
        }
        let store = Self {
            connection: Arc::new(Mutex::new(c)),
            _process_lock: process_lock,
        };
        {
            let c = store.lock()?;
            let tx = c.unchecked_transaction()?;
            let rows = tx
                .prepare("SELECT data FROM jobs WHERE status='sending'")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for row in rows {
                let mut job: Job = serde_json::from_str(&row)?;
                job.status = "needs_review".into();
                job.detail = Some("服务重启中断发送，请现场核对".into());
                job.updated_at = now();
                save_job(&tx, &job)?;
                audit(&tx, "job.recovery", &job.id, "发送中断，转为人工核对")?;
            }
            tx.commit()?;
        }
        Ok(store)
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| anyhow::anyhow!("数据库访问异常"))
    }

    pub fn printers(&self) -> Result<Vec<Printer>> {
        let c = self.lock()?;
        load_all_printers(&c)
    }

    pub fn printer(&self, id: &str) -> Result<Option<Printer>> {
        let c = self.lock()?;
        load_printer(&c, id)
    }

    pub fn add_printer(&self, input: PrinterInput) -> Result<Printer> {
        let p = Printer {
            id: uuid::Uuid::new_v4().to_string(),
            config: input,
            capabilities: json!({}),
            status: "unknown".into(),
            last_seen: None,
            last_error: None,
            created_at: now(),
        };
        let c = self.lock()?;
        ensure_unique_endpoint(&c, &p.config.endpoint, &p.id)?;
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO printers(id,data) VALUES(?1,?2)",
            params![p.id, serde_json::to_string(&p)?],
        )?;
        audit(&tx, "printer.created", &p.id, &p.config.name)?;
        tx.commit()?;
        Ok(p)
    }

    pub fn replace_printer(&self, id: &str, input: PrinterInput) -> Result<Option<Printer>> {
        let c = self.lock()?;
        let Some(mut p) = load_printer(&c, id)? else {
            return Ok(None);
        };
        ensure_unique_endpoint(&c, &input.endpoint, id)?;
        let identity_changed = p.config.endpoint != input.endpoint
            || p.config.adapter != input.adapter
            || p.config.model != input.model;
        let target_changed = identity_changed || p.config.media_width_mm != input.media_width_mm;
        let observation_changed = target_changed || p.config.web_url != input.web_url;
        if observation_changed && pending_count(&c, id)? > 0 {
            anyhow::bail!("设备有未完成任务，无法修改配置");
        }
        p.config = input;
        if observation_changed {
            p.capabilities = json!({});
            p.status = "unknown".into();
            p.last_seen = None;
            p.last_error = None;
        }
        let tx = c.unchecked_transaction()?;
        save_printer(&tx, &p)?;
        if identity_changed {
            crate::agent::channel_links::delete_link_for_printer_tx(&tx, id)?;
            crate::agent::reconcile::delete_printer_identity_tx(&tx, id)?;
        }
        audit(&tx, "printer.updated", id, &p.config.name)?;
        dynamic::schedule_dynamic_batches_tx(&tx, now(), None)?;
        tx.commit()?;
        Ok(Some(p))
    }

    pub fn delete_printer(&self, id: &str) -> Result<bool> {
        let c = self.lock()?;
        if pending_count(&c, id)? > 0 {
            anyhow::bail!("设备有未完成任务，请先处理或停用");
        }
        let tx = c.unchecked_transaction()?;
        let changed = tx.execute("DELETE FROM printers WHERE id=?1", [id])? > 0;
        if changed {
            tx.execute(
                "DELETE FROM printer_print_preferences WHERE printer_id=?1",
                [id],
            )?;
            crate::agent::channel_links::delete_link_for_printer_tx(&tx, id)?;
            crate::agent::reconcile::delete_printer_identity_tx(&tx, id)?;
            audit(&tx, "printer.deleted", id, "删除设备配置，保留历史任务")?;
        }
        tx.commit()?;
        Ok(changed)
    }

    pub fn probe_result(
        &self,
        id: &str,
        expected_target: &str,
        status: &str,
        capabilities: Option<Value>,
        error: Option<String>,
    ) -> Result<()> {
        self.save_probe_result(id, expected_target, None, status, capabilities, error)
            .map(|_| ())
    }

    /// Commit an observation only if the inspected configuration is still current.
    pub(crate) fn record_poll_observation(
        &self,
        observed: &Printer,
        status: &str,
        capabilities: Option<Value>,
        error: Option<String>,
    ) -> Result<bool> {
        self.save_probe_result(
            &observed.id,
            &observed.config.target_fingerprint(),
            Some(&observed.config),
            status,
            capabilities,
            error,
        )
    }

    fn save_probe_result(
        &self,
        id: &str,
        expected_target: &str,
        observed: Option<&PrinterInput>,
        status: &str,
        capabilities: Option<Value>,
        error: Option<String>,
    ) -> Result<bool> {
        let c = self.lock()?;
        let Some(mut p) = load_printer(&c, id)? else {
            return Ok(false);
        };
        if p.config.target_fingerprint() != expected_target
            || observed.is_some_and(|cfg| {
                cfg.web_url != p.config.web_url || cfg.enabled != p.config.enabled
            })
        {
            return Ok(false);
        }
        p.status = status.into();
        if let Some(mut cap) = capabilities {
            preserve_ql_roll_media_kind(&p, &mut cap);
            p.capabilities = cap;
            p.last_seen = Some(now());
        }
        p.last_error = error;
        let tx = c.unchecked_transaction()?;
        save_printer(&tx, &p)?;
        if p.status == "ready" && p.last_error.is_none() {
            dynamic::clear_failed_printer_tx(&tx, id)?;
        }
        dynamic::schedule_dynamic_batches_tx(&tx, now(), None)?;
        tx.commit()?;
        Ok(true)
    }

    /// Saves or clears operator confirmation of whether a 62 mm continuous roll loaded in a
    /// Brother QL-8xx printer is a black/red roll (`dk_2251_bicolor`) or monochrome roll
    /// (`dk_2205_mono`). Stored inside `printers.data` without a DB schema migration and cleared
    /// automatically on subsequent probes if the loaded roll changes away from 62 mm continuous.
    pub fn set_printer_roll_media_kind(
        &self,
        id: &str,
        roll_media_kind: Option<&str>,
    ) -> Result<Option<Printer>> {
        if let Some(kind) = roll_media_kind {
            anyhow::ensure!(
                matches!(kind, "dk_2251_bicolor" | "dk_2205_mono"),
                "标签卷类型无效"
            );
        }
        let c = self.lock()?;
        let Some(mut p) = load_printer(&c, id)? else {
            return Ok(None);
        };
        anyhow::ensure!(
            p.config.adapter == crate::models::ADAPTER_BROTHER_QL,
            "该机型不支持卷类型确认"
        );
        let ql = crate::models::find(&p.config.adapter, &p.config.model)
            .and_then(crate::models::Model::brother_ql)
            .context("不支持该机型")?;
        anyhow::ensure!(ql.options.two_color_black_red, "该机型不支持黑红卷");
        let loaded = &p.capabilities["loaded_media"];
        let is_62_cont = loaded["kind"].as_str() == Some("continuous")
            && loaded["matched_code"].as_str() == Some("62");
        anyhow::ensure!(is_62_cont, "仅 62 mm 连续卷可确认黑红/黑白类型");
        if loaded["two_color_detected"] == true && roll_media_kind != Some("dk_2251_bicolor") {
            anyhow::bail!("设备已识别为黑红卷");
        }
        let stored = roll_media_kind.unwrap_or("unknown");
        p.capabilities["roll_media_kind"] = json!(stored);
        let label = match stored {
            "dk_2251_bicolor" => "确认 62 mm 黑红卷",
            "dk_2205_mono" => "确认 62 mm 黑白卷",
            _ => "重置 62 mm 卷类型确认",
        };
        let tx = c.unchecked_transaction()?;
        save_printer(&tx, &p)?;
        audit(&tx, "printer.roll_media_kind", id, label)?;
        tx.commit()?;
        Ok(Some(p))
    }

    pub fn job(&self, id: &str) -> Result<Option<Job>> {
        let c = self.lock()?;
        load_job(&c, id)
    }

    pub fn idempotent_job(&self, key: &str, fingerprint: &str) -> Result<Option<Job>> {
        let c = self.lock()?;
        let old: Option<(String, String)> = c
            .query_row(
                "SELECT data,fingerprint FROM jobs WHERE idem=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((data, stored)) = old {
            anyhow::ensure!(stored == fingerprint, "重复请求与原任务不同");
            Ok(Some(serde_json::from_str(&data)?))
        } else {
            Ok(None)
        }
    }

    pub fn job_payload(&self, id: &str) -> Result<Vec<u8>> {
        Ok(self
            .lock()?
            .query_row("SELECT payload FROM jobs WHERE id=?1", [id], |r| r.get(0))?)
    }

    // A reused idempotency key with different content is represented by None.
    pub fn enqueue(
        &self,
        job: Job,
        payload: &[u8],
        key: &str,
        fingerprint: &str,
    ) -> Result<Option<(Job, bool)>> {
        let c = self.lock()?;
        let existing: Option<(String, String)> = c
            .query_row(
                "SELECT data,fingerprint FROM jobs WHERE idem=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((data, old)) = existing {
            return if old == fingerprint {
                Ok(Some((serde_json::from_str(&data)?, false)))
            } else {
                Ok(None)
            };
        }
        let p = load_printer(&c, &job.printer_id)?.context("设备不存在")?;
        anyhow::ensure!(p.config.enabled, "设备已停用");
        anyhow::ensure!(
            p.config.target_fingerprint() == job.target_fingerprint,
            "设备配置已变化，请刷新后重试"
        );
        let tx = c.unchecked_transaction()?;
        let job = insert_queued_job(&tx, job, payload, key, fingerprint)?;
        audit(&tx, "job.queued", &job.id, &job.name)?;
        tx.commit()?;
        Ok(Some((job, true)))
    }

    pub fn jobs(&self, page: &Page) -> Result<Value> {
        self.jobs_filtered(&JobsQuery::from_page(page))
    }

    pub fn overview_snapshot(&self) -> Result<OverviewSnapshot> {
        let c = self.lock()?;
        let printers = load_all_printers(&c)?;
        let mut stmt =
            c.prepare("SELECT data FROM jobs ORDER BY created_at DESC, rowid DESC LIMIT 8")?;
        let recent_jobs = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .map(|row| Ok(serde_json::from_str::<Job>(&row?)?))
            .collect::<Result<Vec<_>>>()?;
        let loads = queue::loads(&c)?;
        let counts = counts_conn(&c, printers.len() as i64)?;
        let scheduling_strategy = self.scheduling_strategy_conn(&c)?;
        Ok(OverviewSnapshot {
            printers,
            loads,
            recent_jobs,
            counts,
            scheduling_strategy,
        })
    }

    pub fn counts(&self) -> Result<Value> {
        let c = self.lock()?;
        let printers: i64 = c.query_row("SELECT count(*) FROM printers", [], |r| r.get(0))?;
        counts_conn(&c, printers)
    }

    // The lock and transaction reserve at most one job per printer before any I/O.
    pub fn claim(&self) -> Result<Option<(Job, Printer)>> {
        Ok(self.claim_with(|_, _| Some(()))?.map(|(j, p, ())| (j, p)))
    }

    pub fn transition(
        &self,
        id: &str,
        expected: &[&str],
        status: &str,
        remote: Option<i32>,
        detail: &str,
        action: &str,
    ) -> Result<Option<Job>> {
        self.transition_with_confirmed(id, expected, status, remote, detail, action, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transition_with_confirmed(
        &self,
        id: &str,
        expected: &[&str],
        status: &str,
        remote: Option<i32>,
        detail: &str,
        action: &str,
        confirmed_pages: Option<usize>,
    ) -> Result<Option<Job>> {
        self.transition_with_outcome(
            id,
            expected,
            status,
            remote,
            detail,
            action,
            confirmed_pages,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transition_with_outcome(
        &self,
        id: &str,
        expected: &[&str],
        status: &str,
        remote: Option<i32>,
        detail: &str,
        action: &str,
        confirmed_pages: Option<usize>,
        transmitted_pages: Option<usize>,
    ) -> Result<Option<Job>> {
        let c = self.lock()?;
        let Some(mut job) = load_job(&c, id)? else {
            return Ok(None);
        };
        if !expected.contains(&job.status.as_str()) {
            return Ok(None);
        }
        let old_status = job.status.clone();
        job.status = status.into();
        if remote.is_some() {
            job.remote_job_id = remote;
        }
        if let Some(count) = confirmed_pages {
            if let Some(native) = job.native.as_mut() {
                native.confirmed_pages = Some(count.min(native.output_pages));
            } else {
                job.recovery_mut().confirmed_completed_pages =
                    Some(count.min(job.copies.max(1) as usize));
            }
        }
        job.detail = Some(detail.to_owned());
        job.updated_at = now();
        let tx = c.unchecked_transaction()?;
        let skip_printer = dynamic::on_job_transition_tx(&tx, &mut job, action, transmitted_pages)?;
        save_job(&tx, &job)?;
        if status == "canceled" && old_status != "canceled" {
            page_records::splice_out_job_dependency(&tx, id)?;
        }
        if old_status != status && (old_status == "queued" || status == "queued") {
            queue::bump(&tx)?;
        }
        if status == "completed"
            && old_status != "completed"
            && let Some(native) = &job.native
            && let Some(mut printer) = load_printer(&tx, &job.printer_id)?
        {
            if printer.config.target_fingerprint() == job.target_fingerprint {
                let mut pref_settings = native.settings.clone();
                // Continuation cut phase belongs only to the resumed job, never to saved preferences.
                pref_settings.cut_first_group_n = None;
                crate::print_profiles::adapt_for_printer(&printer, &mut pref_settings);
                let preference = crate::print_preferences::PrintPreference {
                    settings: pref_settings,
                    adapter: printer.config.adapter.clone(),
                    model: printer.config.model.clone(),
                    media_width_mm: printer.config.media_width_mm,
                };
                tx.execute("INSERT INTO printer_print_preferences(printer_id,data,job_id,updated_at) VALUES(?1,?2,?3,?4)
                    ON CONFLICT(printer_id) DO UPDATE SET data=excluded.data,job_id=excluded.job_id,updated_at=excluded.updated_at",
                    params![job.printer_id,serde_json::to_string(&preference)?,job.id,job.updated_at])?;
                if printer.status == "ready" && printer.last_error.is_none() {
                    printer.last_seen = Some(job.updated_at);
                    save_printer(&tx, &printer)?;
                }
            } else {
                audit(
                    &tx,
                    "printer.preference_skipped",
                    &job.printer_id,
                    "设备配置已变化，未更新打印偏好",
                )?;
            }
        }
        audit(&tx, action, id, detail)?;
        if old_status != status {
            dynamic::schedule_dynamic_batches_tx(&tx, job.updated_at, skip_printer.as_deref())?;
        }
        tx.commit()?;
        Ok(Some(job))
    }

    pub fn pending_remote(&self) -> Result<Vec<Job>> {
        let c = self.lock()?;
        let mut stmt = c.prepare("SELECT data FROM jobs WHERE status IN ('submitted','cancel_requested') ORDER BY json_extract(data,'$.updated_at')")?;
        stmt.query_map([], |r| r.get::<_, String>(0))?
            .map(|r| Ok(serde_json::from_str(&r?)?))
            .collect()
    }

    pub fn remote_seen(&self, id: &str, detail: &str) -> Result<()> {
        let c = self.lock()?;
        if let Some(mut job) = load_job(&c, id)?
            && matches!(job.status.as_str(), "submitted" | "cancel_requested")
        {
            job.updated_at = now();
            job.detail = Some(detail.to_owned());
            save_job(&c, &job)?;
        }
        Ok(())
    }

    pub fn audits(&self, page: &Page) -> Result<Value> {
        self.audits_filtered(&AuditQuery::from_page(page))
    }

    pub fn record_audit(&self, action: &str, subject: &str, detail: &str) -> Result<()> {
        let c = self.lock()?;
        audit(&c, action, subject, detail)
    }

    pub fn platform_setting(&self, key: &str) -> Result<Option<String>> {
        let c = self.lock()?;
        Ok(c.query_row(
            "SELECT value FROM platform_settings WHERE key=?1",
            [key],
            |r| r.get(0),
        )
        .optional()?)
    }

    pub fn set_platform_setting(&self, key: &str, value: &str, detail: &str) -> Result<()> {
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO platform_settings(key,value,updated_at) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
            params![key, value, now()],
        )?;
        audit(&tx, "settings.updated", key, detail)?;
        tx.commit()?;
        Ok(())
    }
}

fn load_all_printers(c: &Connection) -> Result<Vec<Printer>> {
    let mut stmt = c.prepare("SELECT data FROM printers ORDER BY rowid DESC")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
}

/// Preserves an operator-confirmed 62 mm QL-8xx roll kind across status polls while the same
/// 62 mm continuous roll remains loaded, and resets it immediately when the roll changes.
fn preserve_ql_roll_media_kind(existing: &Printer, next_cap: &mut Value) {
    if existing.config.adapter != crate::models::ADAPTER_BROTHER_QL || !next_cap.is_object() {
        return;
    }
    let loaded = &next_cap["loaded_media"];
    let is_62_cont = loaded["kind"].as_str() == Some("continuous")
        && loaded["matched_code"].as_str() == Some("62")
        && loaded["two_color_capable"] == true;
    if !is_62_cont {
        next_cap["roll_media_kind"] = json!("unknown");
        return;
    }
    if loaded["two_color_detected"] == true {
        next_cap["roll_media_kind"] = json!("dk_2251_bicolor");
        return;
    }
    if existing.capabilities["loaded_media"]["two_color_detected"] == true {
        next_cap["roll_media_kind"] = json!("unknown");
        return;
    }
    match existing.capabilities["roll_media_kind"].as_str() {
        Some(prev @ ("dk_2251_bicolor" | "dk_2205_mono")) => {
            next_cap["roll_media_kind"] = json!(prev);
        }
        _ => {
            next_cap["roll_media_kind"] = json!("unknown");
        }
    }
}

fn counts_conn(c: &Connection, printer_count: i64) -> Result<Value> {
    let mut queued = 0_i64;
    let mut active = 0_i64;
    let mut attention = 0_i64;
    let mut completed = 0_i64;
    let mut failed_total = 0_i64;
    let mut stmt = c.prepare("SELECT status, count(*) FROM jobs GROUP BY status")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (state, n) = row?;
        match state.as_str() {
            "queued" => queued += n,
            "sending" | "submitted" | "cancel_requested" => active += n,
            "needs_review" | "submitted_unconfirmed" => attention += n,
            "failed" => failed_total += n,
            "completed" => completed += n,
            _ => {}
        }
    }
    if failed_total > 0 {
        attention += failed_total - retention::count_handled_failed(c)?;
    }
    Ok(json!({
        "printers": printer_count,
        "queued": queued,
        "active": active,
        "attention": attention,
        "completed": completed,
    }))
}

pub(crate) fn load_printer(c: &Connection, id: &str) -> Result<Option<Printer>> {
    let data: Option<String> = c
        .query_row("SELECT data FROM printers WHERE id=?1", [id], |r| r.get(0))
        .optional()?;
    data.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
}
pub(crate) fn load_job(c: &Connection, id: &str) -> Result<Option<Job>> {
    let data: Option<String> = c
        .query_row("SELECT data FROM jobs WHERE id=?1", [id], |r| r.get(0))
        .optional()?;
    data.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
}
pub(crate) fn save_printer(c: &Connection, p: &Printer) -> Result<()> {
    c.execute(
        "UPDATE printers SET data=?1 WHERE id=?2",
        params![serde_json::to_string(p)?, p.id],
    )?;
    Ok(())
}
pub(crate) fn save_job(c: &Connection, j: &Job) -> Result<()> {
    let updated_at = if j.updated_at > 0 {
        j.updated_at
    } else {
        j.created_at
    };
    c.execute(
        "UPDATE jobs SET data=?1,status=?2,priority=?4,queue_order=?5,batch_id=?6,updated_at=?7 WHERE id=?3",
        params![
            serde_json::to_string(j)?,
            j.status,
            j.id,
            j.priority,
            j.queue_order,
            j.batch_id,
            updated_at
        ],
    )?;
    if !unresolved(&j.status) {
        let _ = crate::agent::reconcile::maybe_delete_cancelled_printer_after_job_terminal_tx(
            c,
            &j.printer_id,
        )?;
    }
    Ok(())
}
pub(crate) fn audit(c: &Connection, action: &str, subject: &str, detail: &str) -> Result<()> {
    c.execute(
        "INSERT INTO audit(at,action,subject,detail) VALUES(?1,?2,?3,?4)",
        params![now(), action, subject, detail],
    )?;
    Ok(())
}
fn pending_count(c: &Connection, id: &str) -> Result<usize> {
    let mut stmt = c.prepare("SELECT status FROM jobs WHERE printer_id=?1")?;
    let states = stmt
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(states.iter().filter(|s| unresolved(s)).count())
}
fn ensure_unique_endpoint(c: &Connection, endpoint: &str, except: &str) -> Result<()> {
    let n: i64 = c.query_row(
        "SELECT count(*) FROM printers WHERE id!=?1 AND json_extract(data,'$.endpoint')=?2",
        params![except, endpoint],
        |r| r.get(0),
    )?;
    anyhow::ensure!(n == 0, "该设备地址已存在，请编辑已有设备");
    Ok(())
}

#[cfg(test)]
#[path = "store_batch_tests.rs"]
mod batch_tests;
#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
