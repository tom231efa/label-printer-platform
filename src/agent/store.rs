//! SQLite persistence and schema v8 migration for local agents, one-time pair codes,
//! tombstones, auto-registered printers, and reconnected job-outcome reconciliation.

use crate::{
    agent::{PAIR_CODE_TTL_SECS, constant_eq},
    model::{Printer, PrinterInput, digest_hex, now, unresolved},
    store::{Store, audit, load_job, load_printer, save_job, save_printer},
};
use anyhow::{Context, Result, ensure};
use lp_agent_proto::{AgentHello, EnrollRequest, JobOutcome, RecentJobOutcome, TransportKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

/// Persistent metadata of an enrolled local agent.
#[derive(Debug, Clone, Serialize)]
pub struct AgentRecord {
    pub agent_id: String,
    pub name: String,
    pub custom_name: bool,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub agent_version: String,
    pub transports: Vec<TransportKind>,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    pub removed_at: Option<i64>,
}

/// Result of authenticating an `agent_token` against stored SHA-256 hashes.
#[derive(Debug, Clone)]
pub enum TokenCheck {
    Active(AgentRecord),
    Removed { agent_id: String },
    Unknown,
}

/// Plaintext one-time pair code returned once to the administrator.
#[derive(Debug, Clone, Serialize)]
pub struct PairCodeIssued {
    pub id: String,
    pub pair_code: String,
    pub expires_at: i64,
}

/// Credentials issued once upon successful pair-code enrollment.
#[derive(Debug, Clone)]
pub struct EnrolledAgent {
    pub record: AgentRecord,
    pub agent_token: String,
}

/// Schema v8 migration: creates `agents` and `agent_pair_codes` tables without altering v7 data.
pub(crate) fn initialize(c: &Connection, _schema_version: i32) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS agents (
           agent_id TEXT PRIMARY KEY,
           name TEXT NOT NULL,
           custom_name INTEGER NOT NULL DEFAULT 0,
           hostname TEXT NOT NULL,
           os TEXT NOT NULL,
           arch TEXT NOT NULL,
           agent_version TEXT NOT NULL,
           transports TEXT NOT NULL,
           token_hash TEXT NOT NULL UNIQUE,
           created_at INTEGER NOT NULL,
           last_seen_at INTEGER,
           removed_at INTEGER
         );
         CREATE INDEX IF NOT EXISTS agents_token_hash ON agents(token_hash);
         CREATE INDEX IF NOT EXISTS agents_active ON agents(removed_at, created_at);
         CREATE TABLE IF NOT EXISTS agent_pair_codes (
           id TEXT PRIMARY KEY,
           code_hash TEXT NOT NULL UNIQUE,
           created_at INTEGER NOT NULL,
           expires_at INTEGER NOT NULL,
           used_at INTEGER,
           used_by_agent_id TEXT
         );
         CREATE INDEX IF NOT EXISTS agent_pair_codes_expires ON agent_pair_codes(expires_at);",
    )?;
    Ok(())
}

fn map_agent_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentRecord> {
    let transports_raw: String = r.get(7)?;
    let transports: Vec<TransportKind> = serde_json::from_str(&transports_raw).unwrap_or_default();
    Ok(AgentRecord {
        agent_id: r.get(0)?,
        name: r.get(1)?,
        custom_name: r.get::<_, i64>(2)? != 0,
        hostname: r.get(3)?,
        os: r.get(4)?,
        arch: r.get(5)?,
        agent_version: r.get(6)?,
        transports,
        created_at: r.get(8)?,
        last_seen_at: r.get(9)?,
        removed_at: r.get(10)?,
    })
}

const AGENT_SELECT_COLS: &str = "agent_id, name, custom_name, hostname, os, arch, agent_version, transports, created_at, last_seen_at, removed_at";

/// Issues a one-time enrollment pair code valid for `ttl_secs` seconds (default 10 minutes).
pub fn issue_pair_code(store: &Store, ttl_secs: i64) -> Result<PairCodeIssued> {
    let issued_at = now();
    let expires_at = issued_at + ttl_secs.max(1);
    let id = format!("pc_{}", uuid::Uuid::new_v4().simple());
    let pair_code = format!(
        "lp_pair_{}{}",
        uuid::Uuid::new_v4().simple(),
        &uuid::Uuid::new_v4().simple().to_string()[..16]
    );
    let code_hash = digest_hex(pair_code.as_bytes());

    let c = store.lock()?;
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "DELETE FROM agent_pair_codes WHERE used_at IS NULL AND expires_at <= ?1",
        params![issued_at],
    )?;
    tx.execute(
        "INSERT INTO agent_pair_codes(id, code_hash, created_at, expires_at) VALUES(?1, ?2, ?3, ?4)",
        params![id, code_hash, issued_at, expires_at],
    )?;
    audit(&tx, "agent.pair_code_created", &id, "签发代理一次性配对码")?;
    tx.commit()?;
    Ok(PairCodeIssued {
        id,
        pair_code,
        expires_at,
    })
}

/// Validates and atomically redeems a one-time pair code, creating a new agent record with a
/// fresh 256-bit `agent_token` (only its SHA-256 hash is persisted).
pub fn enroll_with_pair_code(store: &Store, req: &EnrollRequest) -> Result<EnrolledAgent> {
    let pair_code = req.pair_code.trim();
    ensure!(
        !pair_code.is_empty() && pair_code.len() <= 128,
        "配对码无效"
    );
    let hostname = clean_field(&req.hostname, 120, "unknown-host")?;
    let os = clean_field(&req.os, 40, "unknown")?;
    let arch = clean_field(&req.arch, 40, "unknown")?;
    let agent_version = clean_field(&req.agent_version, 40, "0.0.0")?;
    let transports = if req.transports.is_empty() {
        vec![TransportKind::Usb]
    } else {
        req.transports.clone()
    };
    let supplied_hash = digest_hex(pair_code.as_bytes());
    let at = now();

    let c = store.lock()?;
    let tx = c.unchecked_transaction()?;
    let row: Option<(String, String, i64, Option<i64>)> = tx
        .query_row(
            "SELECT id, code_hash, expires_at, used_at FROM agent_pair_codes WHERE code_hash = ?1",
            params![supplied_hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((code_id, stored_hash, expires_at, used_at)) = row else {
        anyhow::bail!("配对码无效或已过期");
    };
    ensure!(
        constant_eq(&supplied_hash, &stored_hash) && used_at.is_none() && expires_at > at,
        "配对码无效或已过期"
    );

    let agent_id = format!("ag_{}", uuid::Uuid::new_v4().simple());
    let agent_token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let token_hash = digest_hex(agent_token.as_bytes());

    let redeemed = tx.execute(
        "UPDATE agent_pair_codes SET used_at = ?1, used_by_agent_id = ?2
         WHERE id = ?3 AND used_at IS NULL AND expires_at > ?1",
        params![at, agent_id, code_id],
    )?;
    ensure!(redeemed == 1, "配对码已使用");

    let transports_json = serde_json::to_string(&transports)?;
    tx.execute(
        "INSERT INTO agents(
           agent_id, name, custom_name, hostname, os, arch, agent_version,
           transports, token_hash, created_at, last_seen_at, removed_at
         ) VALUES(?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, NULL)",
        params![
            agent_id,
            hostname,
            hostname,
            os,
            arch,
            agent_version,
            transports_json,
            token_hash,
            at
        ],
    )?;
    audit(
        &tx,
        "agent.enrolled",
        &agent_id,
        &format!("代理已登记：{hostname}（{os}/{arch} v{agent_version}）"),
    )?;
    tx.commit()?;

    Ok(EnrolledAgent {
        record: AgentRecord {
            agent_id,
            name: hostname.clone(),
            custom_name: false,
            hostname,
            os,
            arch,
            agent_version,
            transports,
            created_at: at,
            last_seen_at: None,
            removed_at: None,
        },
        agent_token,
    })
}

/// Verifies an `agent_token` using SHA-256 lookup + constant-time hash comparison.
pub fn verify_agent_token(store: &Store, token: &str) -> Result<TokenCheck> {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Ok(TokenCheck::Unknown);
    }
    let supplied_hash = digest_hex(trimmed.as_bytes());
    let c = store.lock()?;
    let sql = format!("SELECT {AGENT_SELECT_COLS}, token_hash FROM agents WHERE token_hash = ?1");
    let row = c
        .query_row(&sql, params![supplied_hash], |r| {
            let record = map_agent_row(r)?;
            let stored_hash: String = r.get(11)?;
            Ok((record, stored_hash))
        })
        .optional()?;
    let Some((record, stored_hash)) = row else {
        return Ok(TokenCheck::Unknown);
    };
    if !constant_eq(&supplied_hash, &stored_hash) {
        return Ok(TokenCheck::Unknown);
    }
    if record.removed_at.is_some() {
        return Ok(TokenCheck::Removed {
            agent_id: record.agent_id,
        });
    }
    Ok(TokenCheck::Active(record))
}

/// Lists all active (non-removed) agents ordered newest first.
pub fn list_active_agents(store: &Store) -> Result<Vec<AgentRecord>> {
    let c = store.lock()?;
    let sql = format!(
        "SELECT {AGENT_SELECT_COLS} FROM agents WHERE removed_at IS NULL ORDER BY created_at DESC, rowid DESC"
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map([], map_agent_row)?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(anyhow::Error::from)
}

/// Loads one active (non-removed) agent by ID.
pub fn get_active_agent(store: &Store, agent_id: &str) -> Result<Option<AgentRecord>> {
    let c = store.lock()?;
    let sql = format!(
        "SELECT {AGENT_SELECT_COLS} FROM agents WHERE agent_id = ?1 AND removed_at IS NULL"
    );
    Ok(c.query_row(&sql, [agent_id], map_agent_row).optional()?)
}

/// Updates metadata reported in `agent.hello` without overwriting a user-customized display name.
pub fn update_agent_hello(
    store: &Store,
    agent_id: &str,
    hello: &AgentHello,
) -> Result<Option<AgentRecord>> {
    let hostname = clean_field(&hello.hostname, 120, "unknown-host")?;
    let os = clean_field(&hello.os, 40, "unknown")?;
    let arch = clean_field(&hello.arch, 40, "unknown")?;
    let agent_version = clean_field(&hello.agent_version, 40, "0.0.0")?;
    let transports = if hello.transports.is_empty() {
        vec![TransportKind::Usb]
    } else {
        hello.transports.clone()
    };
    let transports_json = serde_json::to_string(&transports)?;
    let at = now();

    let c = store.lock()?;
    let tx = c.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE agents
         SET hostname = ?1,
             name = CASE WHEN custom_name = 0 THEN ?1 ELSE name END,
             os = ?2,
             arch = ?3,
             agent_version = ?4,
             transports = ?5,
             last_seen_at = ?6
         WHERE agent_id = ?7 AND removed_at IS NULL",
        params![
            hostname,
            os,
            arch,
            agent_version,
            transports_json,
            at,
            agent_id
        ],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    let sql = format!("SELECT {AGENT_SELECT_COLS} FROM agents WHERE agent_id = ?1");
    let updated = tx.query_row(&sql, [agent_id], map_agent_row).optional()?;
    tx.commit()?;
    Ok(updated)
}

/// Updates `last_seen_at` for an active agent.
pub fn touch_agent_seen(store: &Store, agent_id: &str) -> Result<()> {
    let c = store.lock()?;
    c.execute(
        "UPDATE agents SET last_seen_at = ?1 WHERE agent_id = ?2 AND removed_at IS NULL",
        params![now(), agent_id],
    )?;
    Ok(())
}

/// Renames an active agent and pins `custom_name = 1` so future reconnects keep this name.
pub fn rename_agent(store: &Store, agent_id: &str, new_name: &str) -> Result<Option<AgentRecord>> {
    let trimmed = new_name.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.len() <= 120 && !trimmed.chars().any(char::is_control),
        "名称无效"
    );
    let c = store.lock()?;
    let tx = c.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE agents SET name = ?1, custom_name = 1 WHERE agent_id = ?2 AND removed_at IS NULL",
        params![trimmed, agent_id],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    audit(&tx, "agent.renamed", agent_id, trimmed)?;
    let sql = format!("SELECT {AGENT_SELECT_COLS} FROM agents WHERE agent_id = ?1");
    let updated = tx.query_row(&sql, [agent_id], map_agent_row).optional()?;
    tx.commit()?;
    Ok(updated)
}

/// Returns all registered printers whose endpoint belongs to `agent_id`.
pub fn printers_for_agent(store: &Store, agent_id: &str) -> Result<Vec<Printer>> {
    let prefix = format!("agent://{agent_id}/");
    Ok(store
        .printers()?
        .into_iter()
        .filter(|p| p.config.endpoint.starts_with(&prefix))
        .collect())
}

/// Finds a registered printer by exact endpoint string.
pub fn find_printer_by_endpoint(store: &Store, endpoint: &str) -> Result<Option<Printer>> {
    let c = store.lock()?;
    let data: Option<String> = c
        .query_row(
            "SELECT data FROM printers WHERE json_extract(data, '$.endpoint') = ?1 LIMIT 1",
            [endpoint],
            |r| r.get(0),
        )
        .optional()?;
    data.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
}

/// Returns true if any printer belonging to `agent_id` has an unresolved job.
pub fn agent_has_unresolved_jobs(store: &Store, agent_id: &str) -> Result<bool> {
    let c = store.lock()?;
    has_unresolved_jobs_conn(&c, agent_id)
}

fn has_unresolved_jobs_conn(c: &Connection, agent_id: &str) -> Result<bool> {
    let prefix = format!("agent://{agent_id}/");
    let mut stmt = c.prepare("SELECT id, data FROM printers")?;
    let printer_ids: Vec<String> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|(id, raw)| {
            let p: Printer = serde_json::from_str(&raw).ok()?;
            p.config.endpoint.starts_with(&prefix).then_some(id)
        })
        .collect();
    for pid in printer_ids {
        if pending_count_conn(c, &pid)? > 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

fn pending_count_conn(c: &Connection, printer_id: &str) -> Result<usize> {
    let mut stmt = c.prepare("SELECT status FROM jobs WHERE printer_id = ?1")?;
    let statuses = stmt
        .query_map([printer_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(statuses.iter().filter(|s| unresolved(s)).count())
}

/// Atomically revokes an agent (leaving a tombstone via `removed_at`) and removes all its printers,
/// reusing the existing deletion rules (blocks when any printer has unresolved jobs; keeps history).
pub fn remove_agent_and_printers(
    store: &Store,
    agent_id: &str,
    online_uninstall: bool,
) -> Result<Option<usize>> {
    let c = store.lock()?;
    let exists: Option<String> = c
        .query_row(
            "SELECT name FROM agents WHERE agent_id = ?1 AND removed_at IS NULL",
            [agent_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(agent_name) = exists else {
        return Ok(None);
    };
    if has_unresolved_jobs_conn(&c, agent_id)? {
        anyhow::bail!("设备有未完成任务，无法卸载");
    }

    let prefix = format!("agent://{agent_id}/");
    let mut stmt = c.prepare("SELECT id, data FROM printers")?;
    let to_remove: Vec<String> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|(id, raw)| {
            let p: Printer = serde_json::from_str(&raw).ok()?;
            p.config.endpoint.starts_with(&prefix).then_some(id)
        })
        .collect();

    let at = now();
    let tx = c.unchecked_transaction()?;
    for pid in &to_remove {
        tx.execute("DELETE FROM printers WHERE id = ?1", [pid])?;
        tx.execute(
            "DELETE FROM printer_print_preferences WHERE printer_id = ?1",
            [pid],
        )?;
        crate::agent::reconcile::delete_printer_identity_tx(&tx, pid)?;
        audit(&tx, "printer.deleted", pid, "随代理卸载删除，保留历史任务")?;
    }
    crate::agent::channel_links::delete_links_for_agent_tx(&tx, agent_id)?;
    crate::agent::reconcile::delete_agent_identities_tx(&tx, agent_id)?;
    tx.execute(
        "UPDATE agents SET removed_at = ?1 WHERE agent_id = ?2 AND removed_at IS NULL",
        params![at, agent_id],
    )?;
    let mode = if online_uninstall {
        "在线远程卸载"
    } else {
        "离线删除"
    };
    audit(
        &tx,
        "agent.uninstalled",
        agent_id,
        &format!("{agent_name}：{mode}（删除 {} 台设备）", to_remove.len()),
    )?;
    tx.commit()?;
    Ok(Some(to_remove.len()))
}

/// Idempotently auto-registers a confirmed agent printer.
/// If a printer with the same endpoint already exists, it is returned untouched (preserving
/// any user-customized display name).
pub fn auto_register_printer(store: &Store, input: PrinterInput) -> Result<(Printer, bool)> {
    let c = store.lock()?;
    let existing: Option<String> = c
        .query_row(
            "SELECT data FROM printers WHERE json_extract(data, '$.endpoint') = ?1 LIMIT 1",
            [&input.endpoint],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(raw) = existing {
        return Ok((serde_json::from_str(&raw)?, false));
    }
    let printer = Printer {
        id: uuid::Uuid::new_v4().to_string(),
        config: input,
        capabilities: json!({}),
        status: "unknown".into(),
        last_seen: None,
        last_error: None,
        created_at: now(),
    };
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO printers(id, data) VALUES(?1, ?2)",
        params![printer.id, serde_json::to_string(&printer)?],
    )?;
    crate::agent::reconcile::record_registered_channel_identity_tx(&tx, &printer, None, None)?;
    audit(
        &tx,
        "printer.auto_registered",
        &printer.id,
        &printer.config.name,
    )?;
    tx.commit()?;
    Ok((printer, true))
}

/// Persists a known hardware serial in the dedicated reconcile identity table.
pub fn record_printer_agent_serial(
    store: &Store,
    printer_id: &str,
    serial: Option<&str>,
) -> Result<()> {
    crate::agent::reconcile::record_registered_channel_identity(store, printer_id, None, serial)
}

/// Marks all printers owned by `agent_id` as `offline` (preserving records and queued jobs).
pub fn mark_agent_printers_offline(store: &Store, agent_id: &str, reason: &str) -> Result<usize> {
    let prefix = format!("agent://{agent_id}/");
    let c = store.lock()?;
    let mut stmt = c.prepare("SELECT data FROM printers")?;
    let printers: Vec<Printer> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|raw| serde_json::from_str::<Printer>(&raw).ok())
        .filter(|p| p.config.endpoint.starts_with(&prefix))
        .collect();
    if printers.is_empty() {
        return Ok(0);
    }
    let normalized = crate::error::normalize_user_reason(reason, "agent_mark_offline", "设备离线");
    let tx = c.unchecked_transaction()?;
    let mut count = 0usize;
    for mut p in printers {
        p.status = "offline".into();
        p.last_error = Some(normalized.clone());
        save_printer(&tx, &p)?;
        count += 1;
    }
    tx.commit()?;
    Ok(count)
}

/// Marks one printer matching `endpoint` as `offline` (e.g. upon USB hotplug detach).
pub fn mark_printer_offline_by_endpoint(
    store: &Store,
    endpoint: &str,
    reason: &str,
) -> Result<bool> {
    let c = store.lock()?;
    let raw: Option<String> = c
        .query_row(
            "SELECT data FROM printers WHERE json_extract(data, '$.endpoint') = ?1 LIMIT 1",
            [endpoint],
            |r| r.get(0),
        )
        .optional()?;
    let Some(raw) = raw else {
        return Ok(false);
    };
    let mut p: Printer = serde_json::from_str(&raw)?;
    p.status = "offline".into();
    p.last_error = Some(crate::error::normalize_user_reason(
        reason,
        "agent_mark_offline",
        "设备离线",
    ));
    let tx = c.unchecked_transaction()?;
    save_printer(&tx, &p)?;
    tx.commit()?;
    Ok(true)
}

/// Updates an agent printer's configured tape width to match freshly observed media when idle.
/// Never touches the printer's display name.
pub fn align_printer_width_if_idle(
    store: &Store,
    printer_id: &str,
    expected_target: &str,
    new_width: u8,
) -> Result<Option<Printer>> {
    let c = store.lock()?;
    let Some(mut p) = load_printer(&c, printer_id)? else {
        return Ok(None);
    };
    if p.config.target_fingerprint() != expected_target
        || p.config.media_width_mm == Some(new_width)
    {
        return Ok(Some(p));
    }
    if pending_count_conn(&c, printer_id)? > 0 {
        return Ok(Some(p));
    }
    p.config.media_width_mm = Some(new_width);
    let tx = c.unchecked_transaction()?;
    save_printer(&tx, &p)?;
    tx.commit()?;
    Ok(Some(p))
}

/// Records an agent-reported post-disconnect outcome onto an existing `needs_review` job as
/// operator guidance and an audit clue. Never silently transitions the job back to `completed`.
pub fn record_reconnected_job_outcome(
    store: &Store,
    agent_id: &str,
    outcome: &RecentJobOutcome,
) -> Result<bool> {
    let prefix = format!("agent://{agent_id}/");
    let c = store.lock()?;
    let Some(mut job) = load_job(&c, &outcome.job_id)? else {
        return Ok(false);
    };
    let Some(printer) = load_printer(&c, &job.printer_id)? else {
        return Ok(false);
    };
    if !printer.config.endpoint.starts_with(&prefix) || job.status != "needs_review" {
        return Ok(false);
    }
    let summary = match outcome.outcome {
        JobOutcome::Completed => format!(
            "代理重连：已完成 {}/{} 张，请确认",
            outcome.confirmed_pages, outcome.total_pages
        ),
        JobOutcome::Uncertain => {
            let reason = match outcome.message.as_deref() {
                Some(raw) => crate::error::normalize_user_reason(
                    raw,
                    "agent_reconnected_uncertain",
                    "执行异常",
                ),
                None => "执行异常".to_owned(),
            };
            format!(
                "代理重连：打印中断（{reason}），已完 {}/{} 张",
                outcome.confirmed_pages, outcome.total_pages
            )
        }
        JobOutcome::PreStartFailed => {
            let reason = match outcome.message.as_deref() {
                Some(raw) => crate::error::normalize_user_reason(
                    raw,
                    "agent_reconnected_pre_start",
                    "发送前失败",
                ),
                None => "发送前失败".to_owned(),
            };
            format!("代理重连：发送前失败（{reason}）")
        }
    };
    let existing = job.detail.as_deref().unwrap_or("");
    if existing.contains(&summary) {
        return Ok(false);
    }
    job.detail = Some(if existing.is_empty() {
        summary.clone()
    } else {
        format!("{existing}；{summary}")
    });
    job.updated_at = now();
    let tx = c.unchecked_transaction()?;
    save_job(&tx, &job)?;
    audit(&tx, "job.agent_reconnected_outcome", &job.id, &summary)?;
    tx.commit()?;
    Ok(true)
}

/// Refreshes `job.updated_at` and detail while a job is actively `sending` through an agent.
pub fn update_sending_progress(store: &Store, job_id: &str, detail: &str) -> Result<()> {
    let c = store.lock()?;
    let Some(mut job) = load_job(&c, job_id)? else {
        return Ok(());
    };
    if job.status != "sending" {
        return Ok(());
    }
    job.detail = Some(detail.to_owned());
    job.updated_at = now();
    let tx = c.unchecked_transaction()?;
    save_job(&tx, &job)?;
    tx.commit()?;
    Ok(())
}

/// Default TTL helper for administrator pair-code issuance.
pub fn issue_default_pair_code(store: &Store) -> Result<PairCodeIssued> {
    issue_pair_code(store, PAIR_CODE_TTL_SECS)
}

fn clean_field(raw: &str, max_len: usize, fallback: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(fallback.to_owned());
    }
    ensure!(
        trimmed.len() <= max_len && !trimmed.chars().any(char::is_control),
        "参数格式无效"
    );
    Ok(trimmed.to_owned())
}

#[doc(hidden)]
pub fn force_expire_pair_code_for_test(store: &Store, id: &str) -> Result<()> {
    let c = store.lock()?;
    c.execute(
        "UPDATE agent_pair_codes SET expires_at = ?1 WHERE id = ?2",
        params![now() - 10, id],
    )?;
    Ok(())
}

/// Ensures an explicit agent endpoint belongs to an active (non-removed) agent.
pub fn ensure_agent_active(store: &Store, agent_id: &str) -> Result<AgentRecord> {
    get_active_agent(store, agent_id)?.context("代理不存在或已删除")
}
