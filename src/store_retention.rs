//! Configurable, batched retention cleanup for expired finished job payloads and audit logs.
use super::Store;
use anyhow::Result;
use rusqlite::{Connection, params};

pub const DEFAULT_JOB_PAYLOAD_BATCH_SIZE: usize = 50;
pub const DEFAULT_VARIANT_PAYLOAD_BATCH_SIZE: usize = 50;
pub const DEFAULT_AUDIT_BATCH_SIZE: usize = 500;
pub const DEFAULT_EDITOR_ASSET_BATCH_SIZE: usize = 50;

/// SQL condition (evaluated with `jobs` in scope) identifying a `failed` job that has already
/// been resolved by an operator (or returned by dynamic-batch handling) and no longer needs
/// manual recovery or its original payload.
pub(super) const HANDLED_FAILED_JOB_SQL: &str = "(
    json_extract(jobs.data, '$.native.recovery.handled_action') IS NOT NULL
    OR json_extract(jobs.data, '$.recovery.handled_action') IS NOT NULL
    OR (
        json_extract(jobs.data, '$.native') IS NULL
        AND EXISTS (
            SELECT 1 FROM audit
            WHERE audit.subject = jobs.id
              AND audit.action IN ('job.recovery_retry', 'job.recovery_abandoned')
        )
    )
)";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RetentionStats {
    pub job_payloads_pruned: usize,
    pub batch_variants_pruned: usize,
    pub audits_deleted: usize,
    pub editor_assets_deleted: usize,
    pub batches_run: usize,
    pub interrupted: bool,
}

impl RetentionStats {
    pub fn any_pruned(&self) -> bool {
        self.job_payloads_pruned > 0
            || self.batch_variants_pruned > 0
            || self.audits_deleted > 0
            || self.editor_assets_deleted > 0
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.job_payloads_pruned > 0 {
            parts.push(format!("任务数据 {} 条", self.job_payloads_pruned));
        }
        if self.batch_variants_pruned > 0 {
            parts.push(format!("批次缓存 {} 条", self.batch_variants_pruned));
        }
        if self.audits_deleted > 0 {
            parts.push(format!("审计记录 {} 条", self.audits_deleted));
        }
        if self.editor_assets_deleted > 0 {
            parts.push(format!("图片资产 {} 个", self.editor_assets_deleted));
        }
        if parts.is_empty() {
            "无可清理过期数据".to_owned()
        } else {
            format!("已清理过期{}", parts.join("、"))
        }
    }
}

pub(super) fn ensure_columns(c: &Connection) -> Result<()> {
    let job_columns = table_columns(c, "jobs")?;
    if !job_columns.iter().any(|n| n == "updated_at") {
        c.execute(
            "ALTER TABLE jobs ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    if !job_columns.iter().any(|n| n == "payload_pruned_at") {
        c.execute("ALTER TABLE jobs ADD COLUMN payload_pruned_at INTEGER", [])?;
    }
    let variant_columns = table_columns(c, "native_batch_variants")?;
    if !variant_columns.iter().any(|n| n == "payload_pruned_at") {
        c.execute(
            "ALTER TABLE native_batch_variants ADD COLUMN payload_pruned_at INTEGER",
            [],
        )?;
    }
    Ok(())
}

pub(super) fn initialize(c: &Connection, schema_version: i32) -> Result<()> {
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS jobs_payload_retention
           ON jobs(payload_pruned_at, status, updated_at);
         CREATE INDEX IF NOT EXISTS native_batch_variants_retention
           ON native_batch_variants(payload_pruned_at, batch_id);
         CREATE INDEX IF NOT EXISTS audit_at
           ON audit(at, seq);",
    )?;
    if schema_version < 6 {
        // One-time backfill from durable JSON so upgraded pre-v6 jobs have indexed updated_at.
        c.execute(
            "UPDATE jobs
             SET updated_at = COALESCE(
                 NULLIF(CAST(json_extract(data, '$.updated_at') AS INTEGER), 0),
                 created_at
             )
             WHERE updated_at = 0",
            [],
        )?;
    }
    Ok(())
}

fn table_columns(c: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = c.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(super) fn count_handled_failed(c: &Connection) -> Result<i64> {
    let sql =
        format!("SELECT count(*) FROM jobs WHERE status='failed' AND {HANDLED_FAILED_JOB_SQL}");
    Ok(c.query_row(&sql, [], |r| r.get(0))?)
}

impl Store {
    /// Clears payload bytes for up to `limit` expired finished jobs while keeping job metadata,
    /// idempotency keys, and batch progress intact. Active jobs and jobs awaiting manual handling
    /// (including unhandled `failed` jobs) are never pruned.
    pub fn prune_expired_job_payloads_batch(
        &self,
        cutoff_ts: i64,
        pruned_at: i64,
        limit: usize,
    ) -> Result<usize> {
        if limit == 0 {
            return Ok(0);
        }
        let c = self.lock()?;
        let sql = format!(
            "SELECT jobs.id FROM jobs
             WHERE jobs.payload_pruned_at IS NULL
               AND jobs.status IN ('completed', 'canceled', 'failed')
               AND jobs.updated_at > 0 AND jobs.updated_at <= ?1
               AND (jobs.status != 'failed' OR {HANDLED_FAILED_JOB_SQL})
             ORDER BY jobs.updated_at ASC, jobs.rowid ASC
             LIMIT ?2"
        );
        let ids: Vec<String> = {
            let mut stmt = c.prepare(&sql)?;
            stmt.query_map(params![cutoff_ts, limit as i64], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        if ids.is_empty() {
            return Ok(0);
        }
        let tx = c.unchecked_transaction()?;
        let mut pruned = 0usize;
        for id in &ids {
            pruned += tx.execute(
                "UPDATE jobs SET payload = X'', payload_pruned_at = ?1
                 WHERE id = ?2 AND payload_pruned_at IS NULL",
                params![pruned_at, id],
            )?;
        }
        tx.commit()?;
        Ok(pruned)
    }

    /// Clears deduplicated batch variant payloads once their batch is no longer active and every
    /// job in that batch is finished, handled, and older than `cutoff_ts`.
    pub fn prune_expired_batch_variants_batch(
        &self,
        cutoff_ts: i64,
        pruned_at: i64,
        limit: usize,
    ) -> Result<usize> {
        if limit == 0 {
            return Ok(0);
        }
        let c = self.lock()?;
        let sql = format!(
            "SELECT v.batch_id, v.variant_id
             FROM native_batch_variants v
             JOIN native_batches b ON b.id = v.batch_id
             WHERE v.payload_pruned_at IS NULL
               AND b.state != 'active'
               AND b.created_at <= ?1
               AND NOT EXISTS (
                   SELECT 1 FROM jobs
                   WHERE jobs.batch_id = v.batch_id
                     AND (
                         jobs.status NOT IN ('completed', 'canceled', 'failed')
                         OR (jobs.status = 'failed' AND NOT {HANDLED_FAILED_JOB_SQL})
                         OR jobs.updated_at <= 0
                         OR jobs.updated_at > ?1
                     )
               )
             ORDER BY b.created_at ASC, v.rowid ASC
             LIMIT ?2"
        );
        let keys: Vec<(String, String)> = {
            let mut stmt = c.prepare(&sql)?;
            stmt.query_map(params![cutoff_ts, limit as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        if keys.is_empty() {
            return Ok(0);
        }
        let tx = c.unchecked_transaction()?;
        let mut pruned = 0usize;
        for (batch_id, variant_id) in &keys {
            pruned += tx.execute(
                "UPDATE native_batch_variants SET payload = X'', payload_pruned_at = ?1
                 WHERE batch_id = ?2 AND variant_id = ?3 AND payload_pruned_at IS NULL",
                params![pruned_at, batch_id, variant_id],
            )?;
        }
        tx.commit()?;
        Ok(pruned)
    }

    /// Deletes up to `limit` expired audit rows older than `cutoff_ts`. Legacy recovery audit
    /// entries still required to recognize an old generic `failed` job as handled are preserved.
    pub fn prune_expired_audits_batch(&self, cutoff_ts: i64, limit: usize) -> Result<usize> {
        if limit == 0 {
            return Ok(0);
        }
        let c = self.lock()?;
        let seqs: Vec<i64> = {
            let mut stmt = c.prepare(
                "SELECT a.seq FROM audit a
                 WHERE a.at <= ?1
                   AND NOT (
                       a.action IN ('job.recovery_retry', 'job.recovery_abandoned')
                       AND EXISTS (
                           SELECT 1 FROM jobs
                           WHERE jobs.id = a.subject
                             AND jobs.status = 'failed'
                             AND json_extract(jobs.data, '$.native') IS NULL
                             AND json_extract(jobs.data, '$.recovery.handled_action') IS NULL
                       )
                   )
                 ORDER BY a.at ASC, a.seq ASC
                 LIMIT ?2",
            )?;
            stmt.query_map(params![cutoff_ts, limit as i64], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        if seqs.is_empty() {
            return Ok(0);
        }
        let tx = c.unchecked_transaction()?;
        let mut deleted = 0usize;
        for seq in seqs {
            deleted += tx.execute("DELETE FROM audit WHERE seq = ?1", [seq])?;
        }
        tx.commit()?;
        Ok(deleted)
    }
}
