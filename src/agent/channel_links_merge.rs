//! Transactional printer merge and reference rewriting for manual USB + Bluetooth Classic linking.
//!
//! Keeps the USB printer record (ID, display name, settings, history) intact, absorbs the
//! Bluetooth Classic printer record, persists the manual channel link, and redirects all
//! database references from `bt_printer.id` to `usb_printer.id` inside a single SQLite
//! transaction.

use crate::{
    model::{Job, Printer, now, unresolved},
    store::audit,
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;

/// Counts of database records updated during one transactional merge (for diagnostics & tests).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MergeCounts {
    pub jobs_updated: usize,
    pub preferences_migrated: bool,
    pub native_batches_updated: usize,
    pub native_batch_variants_updated: usize,
    pub drafts_updated: usize,
    pub templates_updated: usize,
}

pub(crate) fn pending_job_count_tx(tx: &Connection, printer_id: &str) -> Result<usize> {
    let mut stmt = tx.prepare("SELECT status FROM jobs WHERE printer_id = ?1")?;
    let statuses = stmt
        .query_map([printer_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(statuses.iter().filter(|s| unresolved(s)).count())
}

/// Executes the full merge inside an already-open SQLite transaction.
/// Caller must have validated all business preconditions under the database lock.
pub(crate) fn merge_printers_tx(
    tx: &Connection,
    usb_printer: &Printer,
    bt_printer: &Printer,
    agent_id: &str,
    bt_device_key: &str,
) -> Result<MergeCounts> {
    let usb_id = usb_printer.id.as_str();
    let bt_id = bt_printer.id.as_str();
    let usb_fp = usb_printer.config.target_fingerprint();
    let bt_fp = bt_printer.config.target_fingerprint();
    let same_width = usb_printer.config.media_width_mm == bt_printer.config.media_width_mm;
    let mut counts = MergeCounts::default();

    tx.execute(
        "INSERT INTO agent_manual_channel_links(printer_id, agent_id, bt_device_key, created_at)
         VALUES(?1, ?2, ?3, ?4)",
        params![usb_id, agent_id, bt_device_key, now()],
    )?;

    counts.jobs_updated = rewrite_jobs_tx(tx, bt_id, usb_id, &bt_fp, &usb_fp, same_width)?;
    counts.preferences_migrated = migrate_print_preferences_tx(tx, bt_id, usb_id)?;
    counts.native_batches_updated = rewrite_native_batches_tx(tx, bt_id, usb_printer, &usb_fp)?;
    counts.native_batch_variants_updated = rewrite_native_batch_variants_tx(tx, bt_id, usb_id)?;
    counts.drafts_updated = rewrite_drafts_tx(tx, bt_id, usb_id)?;
    counts.templates_updated = rewrite_templates_tx(tx, bt_id, usb_id)?;

    crate::agent::reconcile::merge_linked_printer_identity_tx(
        tx,
        usb_printer,
        bt_printer,
        bt_device_key,
    )?;

    tx.execute("DELETE FROM printers WHERE id = ?1", [bt_id])?;
    audit(
        tx,
        "printer.channels_linked",
        usb_id,
        &format!("已手动关联蓝牙（并入 {}）", bt_printer.config.name),
    )?;
    Ok(counts)
}

fn rewrite_jobs_tx(
    tx: &Connection,
    bt_id: &str,
    usb_id: &str,
    bt_fp: &str,
    usb_fp: &str,
    same_width: bool,
) -> Result<usize> {
    let rows: Vec<(String, String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT id, printer_id, data FROM jobs WHERE printer_id = ?1 OR instr(data, ?1) > 0",
        )?;
        stmt.query_map([bt_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut updated = 0usize;
    for (id, col_pid, raw) in rows {
        let mut job: Job = serde_json::from_str(&raw)?;
        let changed = rewrite_job_for_merge(&mut job, bt_id, usb_id, bt_fp, usb_fp, same_width);
        let new_col_pid = if col_pid == bt_id { usb_id } else { &col_pid };
        if changed || col_pid != new_col_pid {
            tx.execute(
                "UPDATE jobs SET printer_id = ?1, data = ?2 WHERE id = ?3",
                params![new_col_pid, serde_json::to_string(&job)?, id],
            )?;
            updated += 1;
        }
    }
    Ok(updated)
}

pub(crate) fn rewrite_job_for_merge(
    job: &mut Job,
    bt_id: &str,
    usb_id: &str,
    bt_fp: &str,
    usb_fp: &str,
    same_width: bool,
) -> bool {
    let mut changed = false;
    if job.printer_id == bt_id {
        job.printer_id = usb_id.to_owned();
        if same_width && job.target_fingerprint == bt_fp {
            job.target_fingerprint = usb_fp.to_owned();
        }
        changed = true;
    }
    if let Some(native) = job.native.as_mut()
        && let Some(assignment) = native.assignment.as_mut()
        && rewrite_assignment_value(assignment, bt_id, usb_id, usb_fp)
    {
        changed = true;
    }
    changed
}

pub(crate) fn rewrite_assignment_value(
    val: &mut Value,
    bt_id: &str,
    usb_id: &str,
    usb_fp: &str,
) -> bool {
    let Some(obj) = val.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    for field in ["reference_printer_id", "selected_printer_id"] {
        if obj.get(field).and_then(Value::as_str) == Some(bt_id) {
            obj.insert(field.to_owned(), json!(usb_id));
            changed = true;
        }
    }
    if let Some(arr) = obj
        .get_mut("candidate_printer_ids")
        .and_then(Value::as_array_mut)
        && rewrite_id_array(arr, bt_id, usb_id, None)
    {
        changed = true;
    }
    if let Some(arr) = obj
        .get_mut("authorized_targets")
        .and_then(Value::as_array_mut)
        && rewrite_targets_array(arr, bt_id, usb_id, usb_fp)
    {
        changed = true;
    }
    changed
}

fn migrate_print_preferences_tx(tx: &Connection, bt_id: &str, usb_id: &str) -> Result<bool> {
    let usb_has: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM printer_print_preferences WHERE printer_id = ?1)",
        [usb_id],
        |r| r.get(0),
    )?;
    if usb_has {
        tx.execute(
            "DELETE FROM printer_print_preferences WHERE printer_id = ?1",
            [bt_id],
        )?;
        return Ok(false);
    }
    let moved = tx.execute(
        "UPDATE printer_print_preferences SET printer_id = ?1 WHERE printer_id = ?2",
        params![usb_id, bt_id],
    )?;
    Ok(moved > 0)
}

fn rewrite_native_batches_tx(
    tx: &Connection,
    bt_id: &str,
    usb_printer: &Printer,
    usb_fp: &str,
) -> Result<usize> {
    let rows: Vec<(String, String, Option<String>)> = {
        let mut stmt = tx.prepare(
            "SELECT id, data, allocation FROM native_batches
             WHERE instr(data, ?1) > 0 OR (allocation IS NOT NULL AND instr(allocation, ?1) > 0)",
        )?;
        stmt.query_map([bt_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut updated = 0usize;
    for (id, raw_data, raw_alloc) in rows {
        let mut data_val: Value = serde_json::from_str(&raw_data)?;
        let data_changed = rewrite_batch_meta_value(&mut data_val, bt_id, &usb_printer.id);
        let mut alloc_changed = false;
        let next_alloc = match raw_alloc {
            Some(ref raw) => {
                let mut alloc_val: Value = serde_json::from_str(raw)?;
                if rewrite_dynamic_allocation_value(&mut alloc_val, bt_id, usb_printer, usb_fp)? {
                    alloc_changed = true;
                    Some(serde_json::to_string(&alloc_val)?)
                } else {
                    Some(raw.clone())
                }
            }
            None => None,
        };
        if data_changed || alloc_changed {
            tx.execute(
                "UPDATE native_batches SET data = ?1, allocation = ?2 WHERE id = ?3",
                params![serde_json::to_string(&data_val)?, next_alloc, id],
            )?;
            updated += 1;
        }
    }
    Ok(updated)
}

pub(crate) fn rewrite_batch_meta_value(val: &mut Value, bt_id: &str, usb_id: &str) -> bool {
    let Some(obj) = val.as_object_mut() else {
        return false;
    };
    if obj.get("reference_printer_id").and_then(Value::as_str) == Some(bt_id) {
        obj.insert("reference_printer_id".to_owned(), json!(usb_id));
        return true;
    }
    false
}

pub(crate) fn rewrite_dynamic_allocation_value(
    val: &mut Value,
    bt_id: &str,
    usb_printer: &Printer,
    usb_fp: &str,
) -> Result<bool> {
    let Some(obj) = val.as_object_mut() else {
        return Ok(false);
    };
    let mut changed = false;
    if obj
        .get("reference_snapshot")
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        == Some(bt_id)
    {
        obj.insert(
            "reference_snapshot".to_owned(),
            serde_json::to_value(usb_printer)?,
        );
        changed = true;
    }
    if let Some(arr) = obj.get_mut("targets").and_then(Value::as_array_mut)
        && rewrite_targets_array(arr, bt_id, &usb_printer.id, usb_fp)
    {
        changed = true;
    }
    if let Some(failed) = obj
        .get_mut("failed_printers")
        .and_then(Value::as_object_mut)
        && failed.remove(bt_id).is_some()
    {
        changed = true;
    }
    Ok(changed)
}

fn rewrite_native_batch_variants_tx(tx: &Connection, bt_id: &str, usb_id: &str) -> Result<usize> {
    let rows: Vec<(String, String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT batch_id, variant_id, data FROM native_batch_variants WHERE instr(data, ?1) > 0",
        )?;
        stmt.query_map([bt_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut updated = 0usize;
    for (batch_id, variant_id, raw) in rows {
        let mut val: Value = serde_json::from_str(&raw)?;
        if let Some(obj) = val.as_object_mut()
            && obj.get("representative_printer_id").and_then(Value::as_str) == Some(bt_id)
        {
            obj.insert("representative_printer_id".to_owned(), json!(usb_id));
            tx.execute(
                "UPDATE native_batch_variants SET data = ?1 WHERE batch_id = ?2 AND variant_id = ?3",
                params![serde_json::to_string(&val)?, batch_id, variant_id],
            )?;
            updated += 1;
        }
    }
    Ok(updated)
}

fn rewrite_drafts_tx(tx: &Connection, bt_id: &str, usb_id: &str) -> Result<usize> {
    let rows: Vec<(String, String)> = {
        let mut stmt =
            tx.prepare("SELECT id, snapshot FROM editor_drafts WHERE instr(snapshot, ?1) > 0")?;
        stmt.query_map([bt_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut updated = 0usize;
    for (id, raw) in rows {
        let mut snapshot: Value = serde_json::from_str(&raw)?;
        if rewrite_draft_snapshot_value(&mut snapshot, bt_id, usb_id) {
            tx.execute(
                "UPDATE editor_drafts SET snapshot = ?1 WHERE id = ?2",
                params![serde_json::to_string(&snapshot)?, id],
            )?;
            updated += 1;
        }
    }
    Ok(updated)
}

pub(crate) fn rewrite_draft_snapshot_value(val: &mut Value, bt_id: &str, usb_id: &str) -> bool {
    let Some(obj) = val.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    // Color editor drafts store top-level `printer_id`.
    if obj.get("printer_id").and_then(Value::as_str) == Some(bt_id) {
        obj.insert("printer_id".to_owned(), json!(usb_id));
        changed = true;
    }
    // Mono editor drafts store `output_settings.printer_id` and `output_settings.pool.candidate_printer_ids`.
    if let Some(out) = obj
        .get_mut("output_settings")
        .and_then(Value::as_object_mut)
    {
        if out.get("printer_id").and_then(Value::as_str) == Some(bt_id) {
            out.insert("printer_id".to_owned(), json!(usb_id));
            changed = true;
        }
        let primary_after = out
            .get("printer_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(pool) = out.get_mut("pool").and_then(Value::as_object_mut)
            && let Some(cands) = pool
                .get_mut("candidate_printer_ids")
                .and_then(Value::as_array_mut)
            && rewrite_id_array(cands, bt_id, usb_id, primary_after.as_deref())
        {
            changed = true;
        }
    }
    changed
}

fn rewrite_templates_tx(tx: &Connection, bt_id: &str, usb_id: &str) -> Result<usize> {
    let rows: Vec<(String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT id, data FROM editor_resources WHERE kind = 'template' AND instr(data, ?1) > 0",
        )?;
        stmt.query_map([bt_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut updated = 0usize;
    for (id, raw) in rows {
        let mut doc: Value = serde_json::from_str(&raw)?;
        if rewrite_draft_snapshot_value(&mut doc, bt_id, usb_id) {
            tx.execute(
                "UPDATE editor_resources SET data = ?1 WHERE id = ?2",
                params![serde_json::to_string(&doc)?, id],
            )?;
            updated += 1;
        }
    }
    Ok(updated)
}

fn rewrite_id_array(
    arr: &mut Vec<Value>,
    bt_id: &str,
    usb_id: &str,
    exclude_primary: Option<&str>,
) -> bool {
    if !arr.iter().any(|v| v.as_str() == Some(bt_id)) {
        return false;
    }
    let mut seen = HashSet::new();
    let mut next = Vec::with_capacity(arr.len());
    for item in arr.iter() {
        if let Some(s) = item.as_str() {
            let mapped = if s == bt_id { usb_id } else { s };
            if exclude_primary == Some(mapped) {
                continue;
            }
            if seen.insert(mapped.to_owned()) {
                next.push(json!(mapped));
            }
        } else {
            next.push(item.clone());
        }
    }
    *arr = next;
    true
}

fn rewrite_targets_array(arr: &mut Vec<Value>, bt_id: &str, usb_id: &str, usb_fp: &str) -> bool {
    if !arr
        .iter()
        .any(|t| t.get("printer_id").and_then(Value::as_str) == Some(bt_id))
    {
        return false;
    }
    let already_has_usb = arr
        .iter()
        .any(|t| t.get("printer_id").and_then(Value::as_str) == Some(usb_id));
    let mut next = Vec::with_capacity(arr.len());
    let mut usb_inserted = false;
    for mut item in arr.drain(..) {
        let pid = item
            .get("printer_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if pid.as_deref() == Some(bt_id) {
            if already_has_usb || usb_inserted {
                continue;
            }
            if let Some(obj) = item.as_object_mut() {
                obj.insert("printer_id".to_owned(), json!(usb_id));
                obj.insert("target_fingerprint".to_owned(), json!(usb_fp));
            }
            usb_inserted = true;
            next.push(item);
        } else {
            next.push(item);
        }
    }
    *arr = next;
    true
}

pub(crate) fn existing_manual_link_for_printer_tx(
    tx: &Connection,
    printer_id: &str,
) -> Result<Option<(String, String)>> {
    Ok(tx
        .query_row(
            "SELECT agent_id, bt_device_key FROM agent_manual_channel_links WHERE printer_id = ?1",
            [printer_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

pub(crate) fn existing_manual_link_for_bt_tx(
    tx: &Connection,
    agent_id: &str,
    bt_device_key: &str,
) -> Result<Option<String>> {
    Ok(tx
        .query_row(
            "SELECT printer_id FROM agent_manual_channel_links
             WHERE agent_id = ?1 AND bt_device_key = ?2",
            params![agent_id, bt_device_key],
            |r| r.get(0),
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_snapshot_rewrites_mono_pool_and_color_printer_id_with_dedup() {
        let mut mono = json!({
            "document": { "schema_version": 1 },
            "output_settings": {
                "printer_id": "bt-1",
                "pool": {
                    "candidate_printer_ids": ["usb-1", "other-1", "bt-1"],
                    "priority": 50
                }
            }
        });
        assert!(rewrite_draft_snapshot_value(&mut mono, "bt-1", "usb-1"));
        assert_eq!(mono["output_settings"]["printer_id"], "usb-1");
        assert_eq!(
            mono["output_settings"]["pool"]["candidate_printer_ids"],
            json!(["other-1"])
        );

        let mut mono_pool_only = json!({
            "output_settings": {
                "printer_id": "other-1",
                "pool": {
                    "candidate_printer_ids": ["usb-1", "bt-1", "other-2"]
                }
            }
        });
        assert!(rewrite_draft_snapshot_value(
            &mut mono_pool_only,
            "bt-1",
            "usb-1"
        ));
        assert_eq!(mono_pool_only["output_settings"]["printer_id"], "other-1");
        assert_eq!(
            mono_pool_only["output_settings"]["pool"]["candidate_printer_ids"],
            json!(["usb-1", "other-2"])
        );

        let mut color = json!({
            "document": { "schema_version": 2 },
            "printer_id": "bt-1"
        });
        assert!(rewrite_draft_snapshot_value(&mut color, "bt-1", "usb-1"));
        assert_eq!(color["printer_id"], "usb-1");
    }

    #[test]
    fn assignment_rewrites_and_deduplicates_targets_and_candidates() {
        let mut assign = json!({
            "reference_printer_id": "bt-1",
            "selected_printer_id": "bt-1",
            "candidate_printer_ids": ["usb-1", "bt-1", "p-3"],
            "authorized_targets": [
                {"printer_id": "usb-1", "target_fingerprint": "fp-usb", "media_signature": "sig"},
                {"printer_id": "bt-1", "target_fingerprint": "fp-bt", "media_signature": "sig"},
                {"printer_id": "p-3", "target_fingerprint": "fp-3", "media_signature": "sig"}
            ]
        });
        assert!(rewrite_assignment_value(
            &mut assign,
            "bt-1",
            "usb-1",
            "fp-usb"
        ));
        assert_eq!(assign["reference_printer_id"], "usb-1");
        assert_eq!(assign["selected_printer_id"], "usb-1");
        assert_eq!(assign["candidate_printer_ids"], json!(["usb-1", "p-3"]));
        assert_eq!(assign["authorized_targets"].as_array().unwrap().len(), 2);
        assert_eq!(assign["authorized_targets"][0]["printer_id"], "usb-1");
        assert_eq!(assign["authorized_targets"][1]["printer_id"], "p-3");
    }
}
