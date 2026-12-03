//! Session-layer adapter over [`crate::state_commit::commit_verified_wifi_identity`].
//!
//! All runtime Wi-Fi Direct identity or credential writes (`wifi.set_credential`, background
//! `auto_verify_selected_wifi_candidate`, and live `device.probe`) funnel through this adapter,
//! which enforces session-level preconditions (live serial proof for first-time BSSID binding,
//! pre-connect setup anchor checks, and pool credential notifications) while delegating ALL
//! locking, on-disk re-reads, anchor verification, and atomic dual-store persistence to the
//! single authoritative [`crate::state_commit::commit_verified_wifi_identity`] implementation.

use crate::{
    agent_warn,
    selection::{
        SelectedDeviceEntry, WifiAnchorView, canonical_selection_key, check_wifi_anchors_compatible,
    },
    session::DeviceManager,
    state_commit::{self, IdentityWriteError, VerifiedWifiIdentityWrite},
    wifi::secrets::{PersistedWifiDeviceRecord, WifiDeviceIdentity},
};
use lp_agent_proto::{ErrorCode, SecretPassphrase, TransportKind};
use std::sync::Arc;

/// Concise user-facing rejection reason (`<= 20` chars) when live Wi-Fi device identity
/// contradicts locally recorded selection or secret-store anchors.
pub(crate) const WIFI_IDENTITY_MISMATCH_MSG: &str = "设备身份与记录不符";

/// Inputs to [`commit_verified_wifi_identity`].
pub(crate) struct WifiIdentityCommitRequest<'a> {
    pub(crate) device_key: &'a str,
    pub(crate) ssid: &'a str,
    pub(crate) passphrase: Option<SecretPassphrase>,
    pub(crate) identity: WifiDeviceIdentity,
    /// When `true` (read-only `device.probe`), avoid creating a brand-new secret-store entry in
    /// unfiltered standalone mode if none exists yet.
    pub(crate) only_if_secret_present: bool,
    /// When `true` (live verification binding a previously unknown BSSID for the first time),
    /// require live `serial` proof whenever a serial anchor is already recorded.
    pub(crate) require_serial_proof_for_new_bssid: bool,
}

fn non_empty(v: Option<&str>) -> Option<&str> {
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

fn mismatch_err() -> (ErrorCode, String) {
    (ErrorCode::ModelMismatch, WIFI_IDENTITY_MISMATCH_MSG.into())
}

fn find_persisted_record(
    manager: &DeviceManager,
    device_key: &str,
) -> Option<PersistedWifiDeviceRecord> {
    let canon = canonical_selection_key(TransportKind::WifiDirect, device_key);
    manager
        .wifi_pool()
        .secrets()
        .list_persisted_devices()
        .into_iter()
        .find(|r| canonical_selection_key(TransportKind::WifiDirect, &r.device_key) == canon)
}

/// Read-only pre-check verifying whether `incoming` and raw `ssid` are compatible with all
/// already-recorded anchors in `selected` and `persisted` (plus any 12-hex BSSID embedded in
/// `device_key`). Delegates core anchor comparison to [`check_wifi_anchors_compatible`].
pub(crate) fn check_wifi_identity_anchors_match(
    device_key: &str,
    selected: Option<&SelectedDeviceEntry>,
    persisted: Option<&PersistedWifiDeviceRecord>,
    ssid: &str,
    incoming: &WifiDeviceIdentity,
    require_serial_proof_for_new_bssid: bool,
) -> Result<(), (ErrorCode, String)> {
    let in_bssid = incoming.bssid.as_deref().and_then(normalize_bssid_12hex);
    if let (Some(key_bssid), Some(got_bssid)) = (
        normalize_bssid_12hex(device_key.trim()),
        in_bssid.as_deref(),
    ) && key_bssid != got_bssid
    {
        return Err(mismatch_err());
    }

    let incoming_view = WifiAnchorView {
        adapter: incoming.adapter.as_deref(),
        model: incoming.model.as_deref(),
        serial: incoming.serial.as_deref(),
        ssid: Some(ssid),
        bssid: incoming.bssid.as_deref(),
    };

    if let Some(entry) = selected {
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
        .map_err(|_| mismatch_err())?;
    }

    if let Some(rec) = persisted {
        let sec_view = WifiAnchorView {
            adapter: rec.identity.adapter.as_deref(),
            model: rec.identity.model.as_deref(),
            serial: rec.identity.serial.as_deref(),
            ssid: Some(rec.ssid.as_str()),
            bssid: rec.identity.bssid.as_deref(),
        };
        check_wifi_anchors_compatible(sec_view, incoming_view).map_err(|_| mismatch_err())?;
    }

    if require_serial_proof_for_new_bssid {
        let existing_bssid = selected
            .and_then(|e| e.identity.bssid.as_deref())
            .or_else(|| persisted.and_then(|r| r.identity.bssid.as_deref()))
            .and_then(normalize_bssid_12hex);
        let existing_serial = selected
            .and_then(|e| non_empty(e.identity.serial.as_deref()))
            .or_else(|| persisted.and_then(|r| non_empty(r.identity.serial.as_deref())));
        let in_serial = non_empty(incoming.serial.as_deref());
        if existing_bssid.is_none()
            && in_bssid.is_some()
            && existing_serial.is_some()
            && in_serial.is_none()
        {
            return Err(mismatch_err());
        }
    }

    Ok(())
}

/// Verifies live setup verification output against any existing selection/secret anchors for
/// `device_key` before returning a staged setup update.
pub(crate) fn check_existing_wifi_anchors_for_setup(
    manager: &DeviceManager,
    device_key: &str,
    ssid: &str,
    incoming: &WifiDeviceIdentity,
) -> Result<(), (ErrorCode, String)> {
    let persisted = find_persisted_record(manager, device_key);
    let selected = manager.selected_entry(TransportKind::WifiDirect, device_key);
    check_wifi_identity_anchors_match(
        device_key,
        selected.as_ref(),
        persisted.as_ref(),
        ssid,
        incoming,
        true,
    )
}

/// Session-layer entry point that delegates locking, disk re-read, cross-store anchor
/// verification, and atomic dual-store WAL persistence to the single authoritative
/// [`state_commit::commit_verified_wifi_identity`], then notifies the Wi-Fi pool on passphrase
/// updates.
pub(crate) fn commit_verified_wifi_identity(
    manager: &DeviceManager,
    req: WifiIdentityCommitRequest<'_>,
) -> Result<(), (ErrorCode, String)> {
    let key = req.device_key.trim();
    if key.is_empty() || req.ssid.trim().is_empty() {
        return Err((
            ErrorCode::InvalidRequest,
            "设备标识和无线网络名称不能为空".into(),
        ));
    }

    let has_passphrase = req.passphrase.is_some();
    let pool = manager.wifi_pool();
    let selection = manager.selection_store().map(Arc::as_ref);

    state_commit::commit_verified_wifi_identity(
        selection,
        pool.secrets(),
        VerifiedWifiIdentityWrite {
            device_key: key,
            ssid: req.ssid,
            passphrase: req.passphrase,
            identity: req.identity,
            update_secrets_only_if_present: req.only_if_secret_present,
            require_serial_proof_for_new_bssid: req.require_serial_proof_for_new_bssid,
        },
    )
    .map_err(|err| match err {
        IdentityWriteError::AnchorConflict(_) => mismatch_err(),
        IdentityWriteError::SelectionUnavailable(_) => {
            agent_warn!(
                "wifi",
                "本地选择文件已缺失，拒绝写入无线身份或重建选择文件 device={key}"
            );
            (ErrorCode::DeviceNotSelected, "本地选择文件已缺失".into())
        }
        IdentityWriteError::DeviceNotSelected(_) => {
            (ErrorCode::DeviceNotSelected, "设备未选中".into())
        }
        IdentityWriteError::Io(io_err) => (ErrorCode::InternalError, io_err.to_string()),
    })?;

    if has_passphrase {
        pool.note_credential_committed(key);
    }
    Ok(())
}
