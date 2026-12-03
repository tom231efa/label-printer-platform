//! Filtered job search and readable audit log queries.
//! Kept separate from `store.rs` to stay well under the per-file line limit.
use super::{Store, batch, dynamic};
use crate::model::{Job, Page};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Deserialize, Default)]
pub struct JobsQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub status: Option<String>,
    pub q: Option<String>,
}

impl JobsQuery {
    pub fn from_page(page: &Page) -> Self {
        Self {
            limit: page.limit,
            offset: page.offset,
            status: page.status.clone(),
            q: None,
        }
    }
    pub fn page(&self) -> Page {
        Page {
            limit: self.limit,
            offset: self.offset,
            status: self.status.clone(),
        }
    }
}

#[derive(Deserialize, Default)]
pub struct AuditQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub category: Option<String>,
}

impl AuditQuery {
    pub fn from_page(page: &Page) -> Self {
        Self {
            limit: page.limit,
            offset: page.offset,
            category: None,
        }
    }
    pub fn page(&self) -> Page {
        Page {
            limit: self.limit,
            offset: self.offset,
            status: None,
        }
    }
}

fn audit_category_where(category: Option<&str>) -> Option<&'static str> {
    match category.map(str::trim).unwrap_or("") {
        "job" => Some("action LIKE 'job.%'"),
        "printer" => Some("action LIKE 'printer.%'"),
        "batch" => Some("action LIKE 'batch.%'"),
        "editor" => Some(
            "(action LIKE 'template.%' OR action LIKE 'dataset.%' OR action LIKE 'draft.%' OR action LIKE 'asset.%')",
        ),
        "system" => Some("(action LIKE 'settings.%' OR action LIKE 'retention.%')"),
        _ => None,
    }
}

fn lookup_name(c: &Connection, sql: &str, id: &str) -> Option<String> {
    c.query_row(sql, [id], |r| r.get::<_, Option<String>>(0))
        .optional()
        .ok()
        .flatten()
        .flatten()
        .filter(|s| !s.trim().is_empty())
}

fn resolve_subject_label(
    c: &Connection,
    action: &str,
    subject: &str,
    cache: &mut HashMap<String, Option<String>>,
) -> Option<String> {
    if subject.is_empty() {
        return None;
    }
    if let Some(cached) = cache.get(subject) {
        return cached.clone();
    }
    let resolved = match subject {
        "scheduling_strategy" => Some("调度策略".to_owned()),
        "retention" => Some("历史数据".to_owned()),
        _ => {
            let prefix = action.split('.').next().unwrap_or("");
            match prefix {
                "printer" => lookup_name(
                    c,
                    "SELECT json_extract(data,'$.name') FROM printers WHERE id=?1",
                    subject,
                ),
                "job" => lookup_name(
                    c,
                    "SELECT json_extract(data,'$.name') FROM jobs WHERE id=?1",
                    subject,
                ),
                "batch" => {
                    if action == "batch.chunk_returned" {
                        lookup_name(
                            c,
                            "SELECT json_extract(data,'$.name') FROM jobs WHERE id=?1",
                            subject,
                        )
                    } else {
                        lookup_name(c, "SELECT name FROM native_batches WHERE id=?1", subject)
                    }
                }
                "template" | "dataset" => {
                    lookup_name(c, "SELECT name FROM editor_resources WHERE id=?1", subject)
                }
                "draft" => lookup_name(c, "SELECT name FROM editor_drafts WHERE id=?1", subject),
                _ => None,
            }
        }
    };
    cache.insert(subject.to_owned(), resolved.clone());
    resolved
}

fn load_printer_search_index(c: &Connection) -> Result<HashMap<String, (String, String)>> {
    let mut map = HashMap::new();
    let mut stmt = c.prepare(
        "SELECT id, COALESCE(json_extract(data,'$.name'),''), COALESCE(json_extract(data,'$.model'),'') FROM printers",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (id, name, model) = row?;
        map.insert(id, (name.to_lowercase(), model.to_lowercase()));
    }
    Ok(map)
}

fn query_jobs_unfiltered(
    c: &Connection,
    statuses: &[&str],
    limit: usize,
    offset: usize,
) -> Result<(i64, Vec<Job>)> {
    match statuses {
        [] => {
            let total: i64 = c.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))?;
            let mut stmt = c.prepare(
                "SELECT data FROM jobs ORDER BY created_at DESC, rowid DESC LIMIT ?1 OFFSET ?2",
            )?;
            let items = stmt
                .query_map(params![limit as i64, offset as i64], |r| {
                    r.get::<_, String>(0)
                })?
                .map(|row| Ok(serde_json::from_str::<Job>(&row?)?))
                .collect::<Result<Vec<_>>>()?;
            Ok((total, items))
        }
        [single] => {
            let total: i64 =
                c.query_row("SELECT count(*) FROM jobs WHERE status=?1", [single], |r| {
                    r.get(0)
                })?;
            let mut stmt = c.prepare(
                "SELECT data FROM jobs WHERE status=?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2 OFFSET ?3",
            )?;
            let items = stmt
                .query_map(params![single, limit as i64, offset as i64], |r| {
                    r.get::<_, String>(0)
                })?
                .map(|row| Ok(serde_json::from_str::<Job>(&row?)?))
                .collect::<Result<Vec<_>>>()?;
            Ok((total, items))
        }
        many => {
            let placeholders = (1..=many.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let mut values: Vec<rusqlite::types::Value> = many
                .iter()
                .map(|s| rusqlite::types::Value::from((*s).to_owned()))
                .collect();
            let total: i64 = c.query_row(
                &format!("SELECT count(*) FROM jobs WHERE status IN ({placeholders})"),
                rusqlite::params_from_iter(&values),
                |r| r.get(0),
            )?;
            let limit_pos = many.len() + 1;
            let offset_pos = many.len() + 2;
            values.push(rusqlite::types::Value::from(limit as i64));
            values.push(rusqlite::types::Value::from(offset as i64));
            let mut stmt = c.prepare(&format!(
                "SELECT data FROM jobs WHERE status IN ({placeholders}) ORDER BY created_at DESC, rowid DESC LIMIT ?{limit_pos} OFFSET ?{offset_pos}"
            ))?;
            let items = stmt
                .query_map(rusqlite::params_from_iter(&values), |r| {
                    r.get::<_, String>(0)
                })?
                .map(|row| Ok(serde_json::from_str::<Job>(&row?)?))
                .collect::<Result<Vec<_>>>()?;
            Ok((total, items))
        }
    }
}

fn job_matches_tokens(
    job: &Job,
    tokens: &[&str],
    printers: &HashMap<String, (String, String)>,
) -> bool {
    let name = job.name.to_lowercase();
    let detail = job
        .detail
        .as_deref()
        .map(str::to_lowercase)
        .unwrap_or_default();
    let (p_name, p_model) = printers
        .get(&job.printer_id)
        .map(|(n, m)| (n.as_str(), m.as_str()))
        .unwrap_or(("", ""));
    tokens.iter().all(|tok| {
        name.contains(tok) || detail.contains(tok) || p_name.contains(tok) || p_model.contains(tok)
    })
}

fn query_jobs_with_search(
    c: &Connection,
    statuses: &[&str],
    needle: &str,
    limit: usize,
    offset: usize,
) -> Result<(i64, Vec<Job>)> {
    let tokens: Vec<&str> = needle.split_whitespace().collect();
    let printers = load_printer_search_index(c)?;
    let all_rows: Vec<String> = match statuses {
        [] => {
            let mut stmt =
                c.prepare("SELECT data FROM jobs ORDER BY created_at DESC, rowid DESC")?;
            stmt.query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        }
        many => {
            let placeholders = (1..=many.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let values: Vec<rusqlite::types::Value> = many
                .iter()
                .map(|s| rusqlite::types::Value::from((*s).to_owned()))
                .collect();
            let mut stmt = c.prepare(&format!(
                "SELECT data FROM jobs WHERE status IN ({placeholders}) ORDER BY created_at DESC, rowid DESC"
            ))?;
            stmt.query_map(rusqlite::params_from_iter(&values), |r| {
                r.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        }
    };
    let mut total = 0_i64;
    let mut items = Vec::new();
    for raw in all_rows {
        let job: Job = serde_json::from_str(&raw)?;
        if !job_matches_tokens(&job, &tokens, &printers) {
            continue;
        }
        let idx = total as usize;
        total += 1;
        if idx >= offset && items.len() < limit {
            items.push(job);
        }
    }
    Ok((total, items))
}

struct AuditRow {
    seq: i64,
    at: i64,
    action: String,
    subject: String,
    detail: String,
}

fn read_audit_rows(
    c: &rusqlite::Connection,
    where_clause: Option<&str>,
    limit: usize,
    offset: usize,
) -> Result<(i64, Vec<AuditRow>)> {
    let (count_sql, list_sql) = match where_clause {
        Some(clause) => (
            format!("SELECT count(*) FROM audit WHERE {clause}"),
            format!(
                "SELECT seq,at,action,subject,detail FROM audit WHERE {clause} ORDER BY seq DESC LIMIT ?1 OFFSET ?2"
            ),
        ),
        None => (
            "SELECT count(*) FROM audit".to_string(),
            "SELECT seq,at,action,subject,detail FROM audit ORDER BY seq DESC LIMIT ?1 OFFSET ?2"
                .to_string(),
        ),
    };
    let total: i64 = c.query_row(&count_sql, [], |r| r.get(0))?;
    let mut stmt = c.prepare(&list_sql)?;
    let rows = stmt
        .query_map(params![limit as i64, offset as i64], |r| {
            Ok(AuditRow {
                seq: r.get(0)?,
                at: r.get(1)?,
                action: r.get(2)?,
                subject: r.get(3)?,
                detail: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((total, rows))
}

impl Store {
    pub fn jobs_filtered(&self, query: &JobsQuery) -> Result<Value> {
        let c = self.lock()?;
        let page = query.page();
        let (limit, offset) = page.bounds();
        let statuses = page.status_names();
        let needle = query
            .q
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);
        let (total, items) = match needle.as_deref() {
            Some(q) => query_jobs_with_search(&c, &statuses, q, limit, offset)?,
            None => query_jobs_unfiltered(&c, &statuses, limit, offset)?,
        };
        let mut batches = batch::batch_summaries_for_jobs(&c, &items)?;
        let mut waiting = if offset == 0 && (statuses.is_empty() || statuses.contains(&"queued")) {
            dynamic::waiting_batches_conn(&c)?
        } else {
            Vec::new()
        };
        if let Some(q) = needle.as_deref() {
            let tokens: Vec<&str> = q.split_whitespace().collect();
            waiting.retain(|wb| {
                let lower = wb.name.to_lowercase();
                tokens.iter().all(|tok| lower.contains(tok))
            });
        }
        for wb in &waiting {
            batches
                .entry(wb.batch_id.clone())
                .or_insert_with(|| wb.clone());
        }
        let mut out = json!({"items":items,"total":total,"limit":limit,"offset":offset});
        if !batches.is_empty() {
            out["batches"] = serde_json::to_value(batches)?;
        }
        if !waiting.is_empty() {
            out["waiting_batches"] = serde_json::to_value(waiting)?;
        }
        Ok(out)
    }

    pub fn audits_filtered(&self, query: &AuditQuery) -> Result<Value> {
        let c = self.lock()?;
        let (limit, offset) = query.page().bounds();
        let where_clause = audit_category_where(query.category.as_deref());
        let (total, rows) = read_audit_rows(&c, where_clause, limit, offset)?;
        let mut cache = HashMap::new();
        let items: Vec<Value> = rows
            .into_iter()
            .map(|row| {
                let label = resolve_subject_label(&c, &row.action, &row.subject, &mut cache);
                let mut entry = json!({
                    "seq": row.seq,
                    "at": row.at,
                    "action": row.action,
                    "subject": row.subject,
                    "detail": row.detail,
                });
                if let Some(name) = label {
                    entry["subject_label"] = Value::String(name);
                }
                entry
            })
            .collect();
        Ok(json!({"items":items,"total":total,"limit":limit,"offset":offset}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PrinterInput, default_priority, digest_hex, now};
    use std::path::Path;

    fn sample_printer(name: &str, ip: &str) -> PrinterInput {
        PrinterInput {
            name: name.into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: "".into(),
            adapter: "brother_raster".into(),
            endpoint: format!("tcp://{ip}:9100"),
            web_url: None,
            media_width_mm: Some(24),
            enabled: true,
        }
    }

    fn make_job(printer_id: &str, fingerprint: &str, name: &str, detail: Option<&str>) -> Job {
        let t = now();
        Job {
            id: uuid::Uuid::new_v4().to_string(),
            printer_id: printer_id.into(),
            name: name.into(),
            document_format: "image/png".into(),
            copies: 1,
            status: "queued".into(),
            created_at: t,
            updated_at: t,
            remote_job_id: None,
            detail: detail.map(str::to_owned),
            payload_sha256: digest_hex(b"abc"),
            payload_bytes: 3,
            target_fingerprint: fingerprint.into(),
            recovery: None,
            native: None,
            priority: default_priority(),
            queue_order: 0,
            batch_id: None,
        }
    }

    #[test]
    fn jobs_filtered_searches_job_name_printer_name_and_paginates() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let p1 = store
            .add_printer(sample_printer("仓库机", "127.0.21.1"))
            .unwrap();
        let p2 = store
            .add_printer(sample_printer("前台机", "127.0.21.2"))
            .unwrap();
        let fp1 = p1.config.target_fingerprint();
        let fp2 = p2.config.target_fingerprint();
        for (i, (pid, fp, name)) in [
            (&p1.id, &fp1, "快速打印 A"),
            (&p1.id, &fp1, "资产标签 B"),
            (&p2.id, &fp2, "快速打印 C"),
        ]
        .into_iter()
        .enumerate()
        {
            let job = make_job(pid, fp, name, None);
            store
                .enqueue(job, b"abc", &format!("idem-search-{i}"), &format!("fp-{i}"))
                .unwrap();
        }

        let by_name = store
            .jobs_filtered(&JobsQuery {
                limit: Some(10),
                offset: Some(0),
                status: None,
                q: Some("快速打印".into()),
            })
            .unwrap();
        assert_eq!(by_name["total"], 2);
        assert_eq!(by_name["items"].as_array().unwrap().len(), 2);

        let by_printer = store
            .jobs_filtered(&JobsQuery {
                limit: Some(10),
                offset: Some(0),
                status: None,
                q: Some("前台机".into()),
            })
            .unwrap();
        assert_eq!(by_printer["total"], 1);
        assert_eq!(by_printer["items"][0]["name"], "快速打印 C");

        let paged = store
            .jobs_filtered(&JobsQuery {
                limit: Some(1),
                offset: Some(1),
                status: None,
                q: Some("快速打印".into()),
            })
            .unwrap();
        assert_eq!(paged["total"], 2);
        assert_eq!(paged["items"].as_array().unwrap().len(), 1);

        // Verify URL query string deserialization through Axum's Query extractor.
        let axum::extract::Query(parsed) = axum::extract::Query::<JobsQuery>::try_from_uri(
            &"/api/jobs?limit=20&offset=0&status=queued&q=%E5%BF%AB%E9%80%9F"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(parsed.limit, Some(20));
        assert_eq!(parsed.offset, Some(0));
        assert_eq!(parsed.status.as_deref(), Some("queued"));
        assert_eq!(parsed.q.as_deref(), Some("快速"));
    }

    #[test]
    fn audits_filtered_resolves_subject_labels_and_filters_by_category() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let p1 = store
            .add_printer(sample_printer("车间打印机", "127.0.21.3"))
            .unwrap();
        let job = make_job(&p1.id, &p1.config.target_fingerprint(), "机柜标签", None);
        store
            .enqueue(job, b"abc", "idem-audit-1", "fp-audit-1")
            .unwrap();
        store
            .set_platform_setting("scheduling_strategy", "model_and_media", "更新默认策略")
            .unwrap();

        let all = store
            .audits_filtered(&AuditQuery {
                limit: Some(20),
                offset: Some(0),
                category: None,
            })
            .unwrap();
        let items = all["items"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|r| r["action"] == "printer.created" && r["subject_label"] == "车间打印机")
        );
        assert!(
            items
                .iter()
                .any(|r| r["action"] == "job.queued" && r["subject_label"] == "机柜标签")
        );
        assert!(
            items
                .iter()
                .any(|r| r["action"] == "settings.updated" && r["subject_label"] == "调度策略")
        );

        let jobs_only = store
            .audits_filtered(&AuditQuery {
                limit: Some(20),
                offset: Some(0),
                category: Some("job".into()),
            })
            .unwrap();
        assert_eq!(jobs_only["total"], 1);
        assert_eq!(jobs_only["items"][0]["action"], "job.queued");

        let printers_only = store
            .audits_filtered(&AuditQuery {
                limit: Some(20),
                offset: Some(0),
                category: Some("printer".into()),
            })
            .unwrap();
        assert_eq!(printers_only["total"], 1);
        assert_eq!(printers_only["items"][0]["subject_label"], "车间打印机");

        let axum::extract::Query(parsed) = axum::extract::Query::<AuditQuery>::try_from_uri(
            &"/api/audit?limit=20&offset=0&category=printer"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(parsed.limit, Some(20));
        assert_eq!(parsed.offset, Some(0));
        assert_eq!(parsed.category.as_deref(), Some("printer"));
    }
}
