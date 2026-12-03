//! Single authoritative in-memory snapshot mutator for verified Wi-Fi Direct identity updates
//! shared by both runtime verified identity commits (`commit_verified_wifi_identity`) and
//! `lp-agent setup` atomic commits (`commit_setup_state`).

use super::{IdentityWriteError, VerifiedWifiIdentityCommit, VerifiedWifiIdentityWrite};
use crate::{
    selection::{
        SelectedDeviceEntry, SelectedDevicesFile, WifiAnchorView, canonical_selection_key,
        check_wifi_anchors_compatible,
    },
    wifi::secrets::{
        PersistedDeviceMeta, PersistedSecretEntry, PersistedSecretsFile, WifiDeviceIdentity,
        WifiSecretStore,
    },
};
use anyhow::anyhow;
use lp_agent_proto::TransportKind;

/// Validates all identity anchors across `sel_doc`, `sec_doc`, and `write`, enforces serial proof
/// when first binding a BSSID on a device with a recorded serial anchor, and applies the unified
/// anchors to BOTH documents in lockstep so neither store can ever diverge.
pub(super) fn apply_verified_wifi_identity_to_docs(
    sel_doc: Option<&mut SelectedDevicesFile>,
    sec_doc: &mut PersistedSecretsFile,
    write: &VerifiedWifiIdentityWrite<'_>,
    bump_selection_revision: bool,
) -> std::result::Result<VerifiedWifiIdentityCommit, IdentityWriteError> {
    let key = write.device_key.trim();
    if key.is_empty() {
        return Err(IdentityWriteError::Io(anyhow!("设备标识不能为空")));
    }
    let ssid = write.ssid;
    if ssid.trim().is_empty() {
        return Err(IdentityWriteError::Io(anyhow!("网络名称不能为空")));
    }
    if ssid.bytes().any(|b| b.is_ascii_control()) {
        return Err(IdentityWriteError::Io(anyhow!("网络名称不能包含控制字符")));
    }
    let canon = canonical_selection_key(TransportKind::WifiDirect, key);

    let sel_idx = if let Some(doc) = sel_doc.as_deref() {
        let Some(idx) = doc.devices.iter().position(|e| {
            e.transport == TransportKind::WifiDirect
                && canonical_selection_key(e.transport, &e.device_key) == canon
        }) else {
            return Err(IdentityWriteError::DeviceNotSelected("设备未选中".into()));
        };
        Some(idx)
    } else {
        None
    };

    let matched_secret_key = find_matching_secret_key(sec_doc, key, &canon);

    let in_bssid_12 = write
        .identity
        .bssid
        .as_deref()
        .and_then(normalize_bssid_12hex);
    if let (Some(key_bssid), Some(got_bssid)) = (normalize_bssid_12hex(key), in_bssid_12.as_deref())
        && key_bssid != got_bssid
    {
        return Err(IdentityWriteError::AnchorConflict(
            "无线设备地址与设备标识冲突".into(),
        ));
    }

    let incoming_view = WifiAnchorView {
        adapter: write.identity.adapter.as_deref(),
        model: write.identity.model.as_deref(),
        serial: write.identity.serial.as_deref(),
        ssid: Some(ssid),
        bssid: write.identity.bssid.as_deref(),
    };

    // 1. Check incoming anchors against persisted selection entry (if enforced).
    let sel_anchor_copy = sel_doc
        .as_deref()
        .zip(sel_idx)
        .map(|(doc, idx)| doc.devices[idx].clone());
    if let Some(ref entry) = sel_anchor_copy {
        let exp_model = entry.identity.model.as_deref().or(entry.model.as_deref());
        check_wifi_anchors_compatible(
            WifiAnchorView {
                adapter: entry.identity.adapter.as_deref(),
                model: exp_model,
                serial: entry.identity.serial.as_deref(),
                ssid: entry.identity.ssid.as_deref(),
                bssid: entry.identity.bssid.as_deref(),
            },
            incoming_view,
        )
        .map_err(IdentityWriteError::AnchorConflict)?;
    }

    // 2. Check incoming anchors AND selection anchors against existing secrets record (if any).
    let existing_secret: Option<(String, WifiDeviceIdentity)> =
        matched_secret_key.as_deref().and_then(|sk| {
            sec_doc
                .entries
                .get(sk)
                .map(|e| (e.ssid.clone(), e.identity.clone()))
                .or_else(|| {
                    sec_doc
                        .devices
                        .get(sk)
                        .map(|d| (d.ssid.clone(), d.identity.clone()))
                })
        });
    if let Some((ref sec_ssid, ref sec_id)) = existing_secret {
        let sec_view = WifiAnchorView {
            adapter: sec_id.adapter.as_deref(),
            model: sec_id.model.as_deref(),
            serial: sec_id.serial.as_deref(),
            ssid: Some(sec_ssid.as_str()),
            bssid: sec_id.bssid.as_deref(),
        };
        check_wifi_anchors_compatible(sec_view, incoming_view)
            .map_err(IdentityWriteError::AnchorConflict)?;
        if let Some(ref entry) = sel_anchor_copy {
            let exp_model = entry.identity.model.as_deref().or(entry.model.as_deref());
            check_wifi_anchors_compatible(
                WifiAnchorView {
                    adapter: entry.identity.adapter.as_deref(),
                    model: exp_model,
                    serial: entry.identity.serial.as_deref(),
                    ssid: entry.identity.ssid.as_deref(),
                    bssid: entry.identity.bssid.as_deref(),
                },
                sec_view,
            )
            .map_err(IdentityWriteError::AnchorConflict)?;
        }
    }

    // 2b. When binding a previously unknown BSSID for the first time, require live serial proof
    //     whenever either store already holds a serial anchor.
    if write.require_serial_proof_for_new_bssid {
        let existing_bssid = sel_anchor_copy
            .as_ref()
            .and_then(|e| e.identity.bssid.as_deref())
            .or_else(|| {
                existing_secret
                    .as_ref()
                    .and_then(|(_, id)| id.bssid.as_deref())
            })
            .and_then(normalize_bssid_12hex);
        let existing_serial = sel_anchor_copy
            .as_ref()
            .and_then(|e| non_empty_trimmed(e.identity.serial.as_deref()))
            .or_else(|| {
                existing_secret
                    .as_ref()
                    .and_then(|(_, id)| non_empty_trimmed(id.serial.as_deref()))
            });
        let in_serial = non_empty_trimmed(write.identity.serial.as_deref());
        if existing_bssid.is_none()
            && in_bssid_12.is_some()
            && existing_serial.is_some()
            && in_serial.is_none()
        {
            return Err(IdentityWriteError::AnchorConflict(
                "首次绑定无线设备地址缺少序列号验证".into(),
            ));
        }
    }

    let encrypted_pass = match write.passphrase.as_ref() {
        Some(pass) => Some(WifiSecretStore::encrypt_passphrase_for_commit(pass)?),
        None => None,
    };

    // 3. Build unified compatible identity across selection, secrets, and incoming data.
    let unified_id = build_unified_wifi_identity(
        &write.identity,
        existing_secret.as_ref().map(|(_, id)| id),
        sel_anchor_copy.as_ref(),
    );

    // 4. Prepare target selection snapshot (if selection store is present and entry changes).
    let mut selection_updated = false;
    if let (Some(doc), Some(idx)) = (sel_doc, sel_idx) {
        let changed = doc.devices[idx]
            .merge_wifi_identity_checked(ssid, &unified_id)
            .map_err(IdentityWriteError::AnchorConflict)?;
        if changed {
            if bump_selection_revision {
                doc.revision = crate::selection::next_selection_version(doc.revision);
            }
            selection_updated = true;
        }
    }

    // 5. Prepare target secrets snapshot.
    let now = crate::state::unix_now();
    let target_key = matched_secret_key.unwrap_or_else(|| key.to_owned());
    let mut secrets_updated = false;
    if let Some((scheme, ciphertext_b64)) = encrypted_pass {
        sec_doc.devices.remove(&target_key);
        sec_doc.entries.insert(
            target_key,
            PersistedSecretEntry {
                ssid: ssid.to_owned(),
                scheme,
                ciphertext_b64,
                updated_at: now,
                identity: unified_id,
            },
        );
        secrets_updated = true;
    } else if let Some(entry) = sec_doc.entries.get_mut(&target_key) {
        if entry.identity != unified_id || entry.ssid != ssid {
            entry.ssid = ssid.to_owned();
            entry.identity = unified_id;
            entry.updated_at = now;
            secrets_updated = true;
        }
    } else if let Some(meta) = sec_doc.devices.get_mut(&target_key) {
        if meta.identity != unified_id || meta.ssid != ssid {
            meta.ssid = ssid.to_owned();
            meta.identity = unified_id;
            meta.updated_at = now;
            secrets_updated = true;
        }
    } else if !write.update_secrets_only_if_present || selection_updated {
        sec_doc.devices.insert(
            target_key,
            PersistedDeviceMeta {
                ssid: ssid.to_owned(),
                updated_at: now,
                identity: unified_id,
            },
        );
        secrets_updated = true;
    }

    Ok(VerifiedWifiIdentityCommit {
        selection_updated,
        secrets_updated,
    })
}

fn find_matching_secret_key(
    doc: &PersistedSecretsFile,
    trimmed_key: &str,
    canon: &str,
) -> Option<String> {
    if doc.entries.contains_key(trimmed_key) || doc.devices.contains_key(trimmed_key) {
        return Some(trimmed_key.to_owned());
    }
    doc.entries
        .keys()
        .chain(doc.devices.keys())
        .find(|k| canonical_selection_key(TransportKind::WifiDirect, k) == canon)
        .cloned()
}

fn non_empty_trimmed(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

fn normalize_bssid_12hex(raw: &str) -> Option<String> {
    let hex: String = raw
        .bytes()
        .filter(|b| b.is_ascii_hexdigit())
        .map(|b| (b as char).to_ascii_lowercase())
        .collect();
    (hex.len() == 12).then_some(hex)
}

fn non_empty_owned(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn build_unified_wifi_identity(
    incoming: &WifiDeviceIdentity,
    existing_secret: Option<&WifiDeviceIdentity>,
    sel_entry: Option<&SelectedDeviceEntry>,
) -> WifiDeviceIdentity {
    let sel_id = sel_entry.map(|e| &e.identity);
    let sel_model = sel_entry.and_then(|e| e.identity.model.as_deref().or(e.model.as_deref()));
    WifiDeviceIdentity {
        adapter: non_empty_owned(incoming.adapter.as_deref())
            .or_else(|| existing_secret.and_then(|s| non_empty_owned(s.adapter.as_deref())))
            .or_else(|| sel_id.and_then(|s| non_empty_owned(s.adapter.as_deref()))),
        model: non_empty_owned(incoming.model.as_deref())
            .or_else(|| existing_secret.and_then(|s| non_empty_owned(s.model.as_deref())))
            .or_else(|| non_empty_owned(sel_model)),
        serial: non_empty_owned(incoming.serial.as_deref())
            .or_else(|| existing_secret.and_then(|s| non_empty_owned(s.serial.as_deref())))
            .or_else(|| sel_id.and_then(|s| non_empty_owned(s.serial.as_deref()))),
        custom_ssid: incoming.custom_ssid || existing_secret.is_some_and(|s| s.custom_ssid),
        bssid: non_empty_owned(incoming.bssid.as_deref())
            .or_else(|| existing_secret.and_then(|s| non_empty_owned(s.bssid.as_deref())))
            .or_else(|| sel_id.and_then(|s| non_empty_owned(s.bssid.as_deref()))),
        security: incoming
            .security
            .or_else(|| existing_secret.and_then(|s| s.security)),
        confirmed: incoming.confirmed || existing_secret.is_some_and(|s| s.confirmed),
    }
}
