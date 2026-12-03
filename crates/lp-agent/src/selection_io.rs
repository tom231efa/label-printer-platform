//! On-disk JSON I/O, corrupt-file backup, deterministic entry normalization, and cancellation
//! record merging for `{state_dir}/selected_devices.json`.

use super::{
    SELECTED_DEVICES_FILE, SELECTION_SCHEMA_VERSION, SelectedDeviceEntry, SelectedDevicesFile,
    canonical_selection_key,
};
use crate::{service::private_acl, state::write_private_atomic};
use anyhow::{Context, Result, ensure};
use lp_agent_proto::{SelectionCancellation, TransportKind};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub(super) fn read_and_parse_verified_selection(path: &Path) -> Result<SelectedDevicesFile> {
    let raw = private_acl::read_verified_private_file(path)?;
    parse_selection_bytes(&raw)
}

pub(super) fn parse_selection_bytes(raw: &[u8]) -> Result<SelectedDevicesFile> {
    let parsed: SelectedDevicesFile =
        serde_json::from_slice(raw).context("解析设备选择文件失败")?;
    ensure!(
        parsed.version == SELECTION_SCHEMA_VERSION,
        "不支持的设备选择文件版本"
    );
    Ok(parsed)
}

pub(crate) fn write_selection_file(path: &Path, doc: &SelectedDevicesFile) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(doc).context("序列化设备选择文件失败")?;
    write_private_atomic(path, &bytes)
}

pub(crate) fn backup_corrupt_selection_bytes(path: &Path, raw: &[u8]) -> Result<PathBuf> {
    let parent = path.parent().context("设备选择文件路径无效")?;
    let base_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(SELECTED_DEVICES_FILE);
    let ts = crate::state::unix_now();
    let mut candidate = parent.join(format!("{base_name}.corrupt.{ts}"));
    if std::fs::symlink_metadata(&candidate).is_ok() {
        for seq in 1u32..=1000 {
            let next = parent.join(format!("{base_name}.corrupt.{ts}-{seq}"));
            if std::fs::symlink_metadata(&next).is_err() {
                candidate = next;
                break;
            }
        }
        if std::fs::symlink_metadata(&candidate).is_ok() {
            candidate = parent.join(format!("{base_name}.corrupt.{ts}-{}", uuid::Uuid::new_v4()));
        }
    }
    write_private_atomic(&candidate, raw)
        .with_context(|| format!("备份损坏的设备选择文件失败: {}", candidate.display()))?;
    Ok(candidate)
}

pub(super) fn normalize_entries(entries: Vec<SelectedDeviceEntry>) -> Vec<SelectedDeviceEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for mut entry in entries {
        entry.device_key = entry.device_key.trim().to_owned();
        if entry.device_key.is_empty() {
            continue;
        }
        let key = (
            entry.transport,
            canonical_selection_key(entry.transport, &entry.device_key),
        );
        if seen.insert(key) {
            out.push(entry);
        }
    }
    out.sort_by(|a, b| {
        a.transport.cmp(&b.transport).then_with(|| {
            canonical_selection_key(a.transport, &a.device_key)
                .cmp(&canonical_selection_key(b.transport, &b.device_key))
        })
    });
    out
}

pub(super) fn normalize_cancellations(
    cancellations: Vec<SelectionCancellation>,
) -> Vec<SelectionCancellation> {
    let mut seen_ids = HashSet::new();
    let mut out = Vec::new();
    for mut item in cancellations {
        item.id = item.id.trim().to_owned();
        item.device_key = item.device_key.trim().to_owned();
        if item.id.is_empty() || item.device_key.is_empty() {
            continue;
        }
        if seen_ids.insert(item.id.clone()) {
            out.push(item);
        }
    }
    out.sort_by(|a, b| {
        a.transport
            .cmp(&b.transport)
            .then_with(|| {
                canonical_selection_key(a.transport, &a.device_key)
                    .cmp(&canonical_selection_key(b.transport, &b.device_key))
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Merges existing unacknowledged cancellation records with newly created explicit cancellations,
/// dropping any cancellation targeting a `(transport, canonical_key)` that is present in
/// `selected_entries` (re-selected by the operator) and keeping the latest record per channel key.
pub(super) fn merge_pending_cancellations(
    existing: Vec<SelectionCancellation>,
    added: Vec<SelectionCancellation>,
    selected_entries: &[SelectedDeviceEntry],
) -> Vec<SelectionCancellation> {
    let selected_keys: HashSet<(TransportKind, String)> = selected_entries
        .iter()
        .map(|e| {
            (
                e.transport,
                canonical_selection_key(e.transport, &e.device_key),
            )
        })
        .collect();
    let mut by_channel: std::collections::HashMap<(TransportKind, String), SelectionCancellation> =
        std::collections::HashMap::new();
    for item in existing.into_iter().chain(added) {
        let key = (
            item.transport,
            canonical_selection_key(item.transport, &item.device_key),
        );
        if key.1.is_empty() || item.id.trim().is_empty() || selected_keys.contains(&key) {
            continue;
        }
        by_channel.insert(key, item);
    }
    normalize_cancellations(by_channel.into_values().collect())
}
