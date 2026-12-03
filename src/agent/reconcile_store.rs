//! SQLite persistence helpers for local-agent reconciliation: pending job count checks,
//! idle endpoint migration, and Wi-Fi Direct cached online restoration.
//!
//! Deletion of agent printers during reconciliation lives exclusively in `reconcile::snapshot`
//! and requires a [`VerifiedPrinterDeletionEvidence`] token.

use crate::{
    model::unresolved,
    store::{Store, load_printer, save_printer},
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};

fn pending_count_conn(c: &Connection, printer_id: &str) -> Result<usize> {
    let mut stmt = c.prepare("SELECT status FROM jobs WHERE printer_id = ?1")?;
    let statuses = stmt
        .query_map([printer_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(statuses.iter().filter(|s| unresolved(s)).count())
}

/// Migrates a printer's stored primary endpoint (e.g. from an unpaired wireless channel to its
/// remaining bound USB channel) only when the printer has no unresolved jobs and no endpoint
/// collision.
pub fn migrate_printer_endpoint_if_idle(
    store: &Store,
    printer_id: &str,
    new_endpoint: &str,
) -> Result<bool> {
    let c = store.lock()?;
    let Some(mut printer) = load_printer(&c, printer_id)? else {
        return Ok(false);
    };
    if printer.config.endpoint == new_endpoint || pending_count_conn(&c, printer_id)? > 0 {
        return Ok(false);
    }
    let collision: Option<String> = c
        .query_row(
            "SELECT id FROM printers WHERE json_extract(data, '$.endpoint') = ?1 AND id != ?2 LIMIT 1",
            [new_endpoint, printer_id],
            |r| r.get(0),
        )
        .optional()?;
    if collision.is_some() {
        return Ok(false);
    }
    printer.config.endpoint = new_endpoint.to_owned();
    let tx = c.unchecked_transaction()?;
    save_printer(&tx, &printer)?;
    tx.commit()?;
    Ok(true)
}

/// Restores an offline Wi-Fi Direct printer back to its cached online category (`ready` /
/// `port_ready` when prior capabilities indicate ready, otherwise `unknown`) when its AP
/// reappears in agent scans without forcing an active Wi-Fi switch.
pub fn restore_wifi_direct_online_if_offline(store: &Store, printer_id: &str) -> Result<bool> {
    let c = store.lock()?;
    let Some(mut printer) = load_printer(&c, printer_id)? else {
        return Ok(false);
    };
    if printer.status != "offline" {
        return Ok(false);
    }
    let next_status = match printer.capabilities["device_state"]["category"].as_str() {
        Some("ready") => "ready",
        Some("port_ready") => "port_ready",
        _ => "unknown",
    };
    printer.status = next_status.into();
    printer.last_error = None;
    let tx = c.unchecked_transaction()?;
    save_printer(&tx, &printer)?;
    tx.commit()?;
    Ok(true)
}
