//! Persistent queue metadata and atomic pool allocation. All mutations share Store's lock.
use super::{Store, audit, load_job, load_printer, save_job};
use crate::{
    model::{Job, Page, Printer, now},
    scheduling::{PoolPlan, QueueLoad, SchedulingStrategy},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct PoolEnqueueResult {
    pub job: Job,
    pub created: bool,
    pub scheduling: Option<PoolPlan>,
}

pub(super) fn initialize(c: &Connection, schema_version: i32) -> Result<()> {
    let columns = c
        .prepare("PRAGMA table_info(jobs)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !columns.iter().any(|n| n == "priority") {
        c.execute(
            "ALTER TABLE jobs ADD COLUMN priority INTEGER NOT NULL DEFAULT 50",
            [],
        )?;
    }
    if !columns.iter().any(|n| n == "queue_order") {
        c.execute(
            "ALTER TABLE jobs ADD COLUMN queue_order INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    if !columns.iter().any(|n| n == "batch_id") {
        c.execute("ALTER TABLE jobs ADD COLUMN batch_id TEXT", [])?;
    }
    if schema_version < 4 {
        c.execute_batch("DROP INDEX IF EXISTS jobs_queue_order;")?;
    }
    c.execute_batch("CREATE INDEX IF NOT EXISTS jobs_queue_order ON jobs(status,priority DESC,queue_order,created_at);
        CREATE INDEX IF NOT EXISTS jobs_queue_sequence ON jobs(queue_order);
        CREATE INDEX IF NOT EXISTS jobs_batch ON jobs(batch_id);
        CREATE TABLE IF NOT EXISTS queue_state(id INTEGER PRIMARY KEY CHECK(id=1),revision INTEGER NOT NULL);
        INSERT OR IGNORE INTO queue_state(id,revision) VALUES(1,0);
        CREATE TABLE IF NOT EXISTS printer_print_preferences(
            printer_id TEXT PRIMARY KEY,data TEXT NOT NULL,job_id TEXT NOT NULL,updated_at INTEGER NOT NULL);")?;
    // One-time migration preserves legacy FIFO. JSON and indexed columns must
    // agree; this only runs when upgrading pre-v3 databases instead of scanning jobs on every boot.
    if schema_version < 3 {
        let rows = c
            .prepare(
                "SELECT data,priority,queue_order FROM jobs WHERE queue_order=0
            OR json_extract(data,'$.priority') IS NULL OR json_extract(data,'$.queue_order') IS NULL
            ORDER BY created_at,rowid",
            )?
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, u8>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if !rows.is_empty() {
            let tx = c.unchecked_transaction()?;
            for (data, priority, order) in rows {
                let mut job: Job = serde_json::from_str(&data)?;
                job.priority = priority;
                job.queue_order = if order > 0 { order } else { next_order(&tx)? };
                save_job(&tx, &job)?;
            }
            bump(&tx)?;
            tx.commit()?;
        }
    }
    Ok(())
}

fn next_order(c: &Connection) -> Result<i64> {
    let maximum: i64 = c.query_row("SELECT COALESCE(MAX(queue_order),0) FROM jobs", [], |r| {
        r.get(0)
    })?;
    maximum.checked_add(1).context("队列顺序已达上限")
}
pub(super) fn bump(c: &Connection) -> Result<()> {
    let changed = c.execute(
        "UPDATE queue_state SET revision=revision+1 WHERE id=1 AND revision<9223372036854775807",
        [],
    )?;
    ensure!(changed == 1, "队列更新失败，请重试");
    Ok(())
}
fn revision(c: &Connection) -> Result<i64> {
    Ok(
        c.query_row("SELECT revision FROM queue_state WHERE id=1", [], |r| {
            r.get(0)
        })?,
    )
}

/// Reserves `count` contiguous `queue_order` slots immediately after `after_order`, shifting any
/// later jobs forward so retried recovery chunks preserve their place ahead of downstream chunks.
pub(super) fn reserve_queue_slots_after(
    c: &Connection,
    after_order: i64,
    count: usize,
) -> Result<i64> {
    if count == 0 || after_order <= 0 {
        return next_order(c);
    }
    let shift = i64::try_from(count).context("队列顺序已达上限")?;
    c.execute(
        "UPDATE jobs SET queue_order=queue_order+?1,
             data=json_set(data,'$.queue_order',queue_order+?1)
         WHERE queue_order>?2",
        params![shift, after_order],
    )?;
    after_order.checked_add(1).context("队列顺序已达上限")
}

/// Caller supplies a transaction and keeps its lock. Batch and standalone paths
/// must use this helper so both durable sort fields and JSON are assigned once.
pub(crate) fn insert_queued_job(
    c: &Connection,
    job: Job,
    payload: &[u8],
    key: &str,
    fingerprint: &str,
) -> Result<Job> {
    insert_queued_job_with_order(c, job, payload, key, fingerprint, None)
}

pub(super) fn insert_queued_job_with_order(
    c: &Connection,
    mut job: Job,
    payload: &[u8],
    key: &str,
    fingerprint: &str,
    fixed_order: Option<i64>,
) -> Result<Job> {
    ensure!(job.status == "queued", "仅排队中任务可入队");
    ensure!(job.priority <= 100, "优先级须在 0–100 之间");
    let batch_owns_key: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM native_batches WHERE idem=?1)",
        [key],
        |row| row.get(0),
    )?;
    ensure!(!batch_owns_key, "重复请求与原内容不一致");
    if let Some(native) = &job.native {
        let printer = load_printer(c, &job.printer_id)?.context("设备已删除，请重新预览")?;
        crate::print_profiles::validate_media_signature(
            &printer,
            native.media_signature.as_deref(),
        )?;
    }
    job.queue_order = match fixed_order {
        Some(order) => order,
        None => next_order(c)?,
    };
    let updated_at = if job.updated_at > 0 {
        job.updated_at
    } else {
        job.created_at
    };
    c.execute(
        "INSERT INTO jobs(id,printer_id,status,created_at,updated_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            job.id,
            job.printer_id,
            job.status,
            job.created_at,
            updated_at,
            serde_json::to_string(&job)?,
            payload,
            key,
            fingerprint,
            job.priority,
            job.queue_order,
            job.batch_id
        ],
    )?;
    bump(c)?;
    Ok(job)
}

/// Persists a permanently failed batch segment job (e.g. when dynamic scheduling hits a fatal
/// planning/media/payload-limit error on all remaining candidates) without leaving unassigned
/// ranges stuck waiting forever.
pub(crate) fn insert_failed_job(
    c: &Connection,
    mut job: Job,
    payload: &[u8],
    key: &str,
    fingerprint: &str,
) -> Result<Job> {
    ensure!(job.status == "failed", "仅失败任务可写入失败记录");
    ensure!(job.priority <= 100, "优先级须在 0–100 之间");
    job.queue_order = next_order(c)?;
    let updated_at = if job.updated_at > 0 {
        job.updated_at
    } else {
        job.created_at
    };
    c.execute(
        "INSERT INTO jobs(id,printer_id,status,created_at,updated_at,data,payload,idem,fingerprint,priority,queue_order,batch_id)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            job.id,
            job.printer_id,
            job.status,
            job.created_at,
            updated_at,
            serde_json::to_string(&job)?,
            payload,
            key,
            fingerprint,
            job.priority,
            job.queue_order,
            job.batch_id
        ],
    )?;
    bump(c)?;
    Ok(job)
}

pub(super) fn loads(c: &Connection) -> Result<BTreeMap<String, QueueLoad>> {
    loads_excluding(c, None)
}

pub(super) fn loads_excluding(
    c: &Connection,
    exclude_job_id: Option<&str>,
) -> Result<BTreeMap<String, QueueLoad>> {
    let mut result = BTreeMap::<String, QueueLoad>::new();
    let mut statement = c.prepare(
        "SELECT id, data FROM jobs WHERE status IN
        ('queued','sending','submitted','cancel_requested','needs_review','submitted_unconfirmed')",
    )?;
    for row in statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, data) = row?;
        if exclude_job_id == Some(id.as_str()) {
            continue;
        }
        let job: Job = serde_json::from_str(&data)?;
        let entry = result.entry(job.printer_id).or_default();
        if job.status == "queued" {
            entry.queued_jobs = entry.queued_jobs.saturating_add(1);
            let pages = job
                .native
                .as_ref()
                .map_or(job.copies.max(1) as u64, |n| n.output_pages as u64);
            entry.queue_pages = entry.queue_pages.saturating_add(pages);
            entry.oldest_queued_at = Some(
                entry
                    .oldest_queued_at
                    .map_or(job.created_at, |at| at.min(job.created_at)),
            );
        } else {
            entry.unsettled_jobs = entry.unsettled_jobs.saturating_add(1);
        }
    }
    Ok(result)
}

/// Why the queued jobs of one printer are not being sent. The checks and their order mirror
/// the WHERE clause of `Store::claim`; `ready` means the scheduler may take the job.
fn printer_hold(c: &Connection, printer_id: &str) -> Result<Value> {
    let Some(printer) = load_printer(c, printer_id)? else {
        return Ok(json!({"code":"printer_missing"}));
    };
    let status = printer.status.as_str();
    let code = if !printer.config.enabled {
        "printer_disabled"
    } else if matches!(status, "offline" | "stopped" | "busy") {
        match status {
            "offline" => "printer_offline",
            "stopped" => "printer_stopped",
            _ => "printer_busy",
        }
    } else if matches!(
        printer.config.adapter.as_str(),
        "brother_raster" | "epson_labelworks"
    ) && status == "unknown"
        && printer.last_seen.is_some()
    {
        "status_unknown"
    } else {
        ""
    };
    if !code.is_empty() {
        let state = &printer.capabilities["device_state"];
        let label = state["label"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "就绪");
        let action = state["issues"][0]["action"]
            .as_str()
            .filter(|s| !s.is_empty());
        let mut hold = json!({"code":code,"printer_status":status});
        if let Some(label) = label {
            hold["label"] = json!(label);
        }
        if let Some(action) = action {
            hold["action"] = json!(action);
        }
        return Ok(hold);
    }
    let blocker = c
        .query_row(
            "SELECT data FROM jobs WHERE printer_id=?1 AND status IN
            ('sending','submitted','cancel_requested','needs_review','submitted_unconfirmed')
            ORDER BY created_at,rowid LIMIT 1",
            [printer_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    Ok(match blocker {
        Some(data) => {
            let job: Job = serde_json::from_str(&data)?;
            json!({"code":"unsettled_job","printer_status":status,
                "job":{"id":job.id,"name":job.name,"status":job.status}})
        }
        None => json!({"code":"ready","printer_status":status}),
    })
}

/// For every queued job, how many queued jobs of the same printer are sent before it.
fn queued_ahead(c: &Connection) -> Result<BTreeMap<String, u32>> {
    let mut seen = BTreeMap::<String, u32>::new();
    let mut result = BTreeMap::new();
    let mut statement = c.prepare(
        "SELECT id,printer_id FROM jobs WHERE status='queued'
        ORDER BY priority DESC,queue_order ASC,created_at,rowid",
    )?;
    for row in statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, printer_id) = row?;
        let count = seen.entry(printer_id).or_default();
        result.insert(id, *count);
        *count += 1;
    }
    Ok(result)
}

impl Store {
    pub fn printer_has_unsettled_jobs(&self, printer_id: &str) -> Result<bool> {
        Ok(self.lock()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE printer_id=?1 AND status IN
            ('sending','submitted','cancel_requested','needs_review','submitted_unconfirmed'))",
            [printer_id],
            |r| r.get(0),
        )?)
    }
    pub fn printer_has_sending_jobs(&self, printer_id: &str) -> Result<bool> {
        Ok(self.lock()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE printer_id=?1 AND status='sending')",
            [printer_id],
            |r| r.get(0),
        )?)
    }
    /// True when any printer registration targeting the same canonical host IP has a `sending` job.
    pub fn host_has_sending_jobs(&self, endpoint: &str) -> Result<bool> {
        let host = crate::device_lock_key(endpoint);
        let c = self.lock()?;
        let mut stmt = c.prepare(
            "SELECT DISTINCT json_extract(p.data,'$.endpoint')
             FROM jobs j JOIN printers p ON p.id=j.printer_id
             WHERE j.status='sending'",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, Option<String>>(0))? {
            if let Some(ep) = row?
                && crate::device_lock_key(&ep) == host
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn queue_loads(&self) -> Result<BTreeMap<String, QueueLoad>> {
        let c = self.lock()?;
        loads(&c)
    }

    pub fn queue(&self, page: &Page) -> Result<Value> {
        let c = self.lock()?;
        let (limit, offset) = page.bounds();
        let total: i64 =
            c.query_row("SELECT count(*) FROM jobs WHERE status='queued'", [], |r| {
                r.get(0)
            })?;
        let jobs = c
            .prepare(
                "SELECT data FROM jobs WHERE status='queued'
            ORDER BY priority DESC,queue_order ASC,created_at,rowid LIMIT ?1 OFFSET ?2",
            )?
            .query_map(params![limit as i64, offset as i64], |r| {
                r.get::<_, String>(0)
            })?
            .map(|r| Ok(serde_json::from_str::<Job>(&r?)?))
            .collect::<Result<Vec<_>>>()?;
        let ahead = queued_ahead(&c)?;
        let mut holds = BTreeMap::<String, Value>::new();
        let mut items = Vec::with_capacity(jobs.len());
        for job in jobs {
            if !holds.contains_key(&job.printer_id) {
                holds.insert(job.printer_id.clone(), printer_hold(&c, &job.printer_id)?);
            }
            let mut hold = holds[&job.printer_id].clone();
            hold["ahead"] = json!(ahead.get(&job.id).copied().unwrap_or(0));
            let mut item = serde_json::to_value(&job)?;
            item["hold"] = hold;
            items.push(item);
        }
        let mut out = json!({"revision":revision(&c)?,"items":items,"total":total,"limit":limit,"offset":offset,
            "ordering":"priority_desc_queue_order_asc","priority_min":0,"priority_max":100});
        if offset == 0 {
            let waiting = super::dynamic::waiting_batches_conn(&c)?;
            if !waiting.is_empty() {
                out["waiting_batches"] = serde_json::to_value(waiting)?;
            }
        }
        Ok(out)
    }

    pub fn move_queued(
        &self,
        id: &str,
        priority: u8,
        before_job_id: Option<&str>,
        expected_revision: i64,
    ) -> Result<Value> {
        ensure!(priority <= 100, "优先级须在 0–100 之间");
        let c = self.lock()?;
        ensure!(
            revision(&c)? == expected_revision,
            "队列已变化，请刷新后重试"
        );
        let mut job = load_job(&c, id)?.context("任务不存在")?;
        ensure!(job.status == "queued", "仅排队中任务可调整顺序");
        if let Some(before) = before_job_id {
            ensure!(before != id, "任务不能移动到自己之前");
            let target = load_job(&c, before)?.context("目标排队任务不存在")?;
            ensure!(
                target.status == "queued" && target.priority == priority,
                "仅同优先级排队任务可调整顺序"
            );
        }
        let mut group = c
            .prepare(
                "SELECT data FROM jobs WHERE status='queued' AND priority=?1 AND id!=?2
            ORDER BY queue_order,created_at,rowid",
            )?
            .query_map(params![priority, id], |r| r.get::<_, String>(0))?
            .map(|r| Ok(serde_json::from_str::<Job>(&r?)?))
            .collect::<Result<Vec<_>>>()?;
        let index = if let Some(before) = before_job_id {
            group
                .iter()
                .position(|j| j.id == before)
                .context("队列目标已变化")?
        } else {
            group.len()
        };
        job.priority = priority;
        job.updated_at = now();
        group.insert(index, job);
        let tx = c.unchecked_transaction()?;
        let mut next = next_order(&tx)?;
        for item in &mut group {
            item.queue_order = next;
            next = next.checked_add(1).context("队列更新失败，请重试")?;
            save_job(&tx, item)?;
        }
        bump(&tx)?;
        let changed = group
            .into_iter()
            .find(|j| j.id == id)
            .context("排序结果缺少目标")?;
        audit(
            &tx,
            "job.reordered",
            id,
            &format!(
                "调整顺序：优先级 {priority}，{}",
                if before_job_id.is_some() {
                    "移至指定任务之前"
                } else {
                    "移至末尾"
                }
            ),
        )?;
        let revision = revision(&tx)?;
        tx.commit()?;
        Ok(json!({"job":changed,"revision":revision,"ordering":"priority_desc_queue_order_asc"}))
    }

    /// Scans claimable queued jobs in strict `(priority DESC, queue_order ASC, created_at, rowid)`
    /// order (at most one front job per printer) and atomically claims the first one accepted by
    /// `accept`. Skipping a printer whose agent concurrency slot is full prevents head-of-line
    /// blocking across independent transports or agents.
    pub fn claim_with<F, T>(&self, mut accept: F) -> Result<Option<(Job, Printer, T)>>
    where
        F: FnMut(&Job, &Printer) -> Option<T>,
    {
        let c = self.lock()?;
        let mut stmt = c.prepare(
            "SELECT j.data,p.data FROM jobs j JOIN printers p ON p.id=j.printer_id
             WHERE j.status='queued' AND COALESCE(json_extract(p.data,'$.enabled'),1)=1
               AND COALESCE(json_extract(p.data,'$.status'),'unknown') NOT IN ('offline','stopped','busy')
               AND NOT (json_extract(p.data,'$.adapter') NOT IN ('ipp','raw_tcp')
                 AND json_extract(p.data,'$.status')='unknown' AND json_extract(p.data,'$.last_seen') IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM jobs b WHERE b.printer_id=j.printer_id
                 AND b.status IN ('sending','submitted','cancel_requested','needs_review','submitted_unconfirmed'))
               AND NOT EXISTS (SELECT 1 FROM job_dependencies d JOIN jobs pred ON pred.id=d.after_job_id
                 WHERE d.job_id=j.id AND pred.status!='completed')
             ORDER BY j.priority DESC,j.queue_order ASC,j.created_at,j.rowid",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        let mut seen = std::collections::HashSet::new();
        let mut chosen: Option<(Job, Printer, T)> = None;
        for (job_data, printer_data) in rows {
            let job: Job = serde_json::from_str(&job_data)?;
            if !seen.insert(job.printer_id.clone()) {
                continue;
            }
            let printer: Printer = serde_json::from_str(&printer_data)?;
            if let Some(token) = accept(&job, &printer) {
                chosen = Some((job, printer, token));
                break;
            }
        }
        let Some((mut job, printer, token)) = chosen else {
            return Ok(None);
        };
        job.status = "sending".into();
        job.updated_at = now();
        job.detail = Some("准备发送任务".into());
        let tx = c.unchecked_transaction()?;
        save_job(&tx, &job)?;
        bump(&tx)?;
        audit(&tx, "job.claimed", &job.id, "开始调度任务")?;
        tx.commit()?;
        Ok(Some((job, printer, token)))
    }

    /// Printer IDs that currently have at least one claimable queued job waiting for dispatch.
    pub fn claimable_queued_printer_ids(&self) -> Result<Vec<String>> {
        let c = self.lock()?;
        let mut stmt = c.prepare(
            "SELECT DISTINCT j.printer_id FROM jobs j JOIN printers p ON p.id=j.printer_id
             WHERE j.status='queued' AND COALESCE(json_extract(p.data,'$.enabled'),1)=1
               AND COALESCE(json_extract(p.data,'$.status'),'unknown') NOT IN ('offline','stopped','busy')
               AND NOT (json_extract(p.data,'$.adapter') NOT IN ('ipp','raw_tcp')
                 AND json_extract(p.data,'$.status')='unknown' AND json_extract(p.data,'$.last_seen') IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM jobs b WHERE b.printer_id=j.printer_id
                 AND b.status IN ('sending','submitted','cancel_requested','needs_review','submitted_unconfirmed'))
               AND NOT EXISTS (SELECT 1 FROM job_dependencies d JOIN jobs pred ON pred.id=d.after_job_id
                 WHERE d.job_id=j.id AND pred.status!='completed')",
        )?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    pub fn scheduling_strategy(&self) -> Result<SchedulingStrategy> {
        let c = self.lock()?;
        self.scheduling_strategy_conn(&c)
    }

    pub(super) fn scheduling_strategy_conn(&self, c: &Connection) -> Result<SchedulingStrategy> {
        let value: Option<String> = c
            .query_row(
                "SELECT value FROM platform_settings WHERE key='scheduling_strategy'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let Some(value) = value else {
            return Ok(SchedulingStrategy::default());
        };
        SchedulingStrategy::parse(&value).with_context(|| format!("调度策略无效：{value}"))
    }

    pub fn set_scheduling_strategy(
        &self,
        strategy: SchedulingStrategy,
    ) -> Result<SchedulingStrategy> {
        self.set_platform_setting(
            "scheduling_strategy",
            strategy.as_str(),
            &format!("默认调度策略：{}", strategy.label()),
        )?;
        Ok(strategy)
    }
}

#[cfg(test)]
#[path = "store_queue_tests.rs"]
mod tests;
