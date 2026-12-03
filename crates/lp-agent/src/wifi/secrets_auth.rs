//! Wi-Fi Direct authentication failure tracking and passphrase resolution.

use super::WifiSecretStore;
use crate::wifi::{WifiError, WifiResult};
use lp_agent_proto::{
    CatalogWifiDirectRule, SecretPassphrase, WifiCredentialState, WifiSecurityKind,
};
use std::{collections::HashMap, sync::Mutex};

/// Source of the passphrase selected for a single Wi-Fi Direct connection attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassphraseSource {
    /// Open SoftAP (no passphrase required).
    Open,
    /// Administrator-configured passphrase from [`WifiSecretStore`].
    Configured(SecretPassphrase),
    /// Single documented factory default passphrase from `CatalogWifiDirectRule` (tried at most once).
    DocumentedDefaultOnce(SecretPassphrase),
}

impl PassphraseSource {
    /// Returns the secret passphrase reference if authentication requires one.
    pub fn passphrase(&self) -> Option<&SecretPassphrase> {
        match self {
            Self::Open => None,
            Self::Configured(pw) | Self::DocumentedDefaultOnce(pw) => Some(pw),
        }
    }

    /// Returns `true` when this passphrase came from the one-shot documented factory default rule.
    pub const fn is_documented_default(&self) -> bool {
        matches!(self, Self::DocumentedDefaultOnce(_))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct DeviceAuthEntry {
    /// Once `true`, the documented factory default passphrase failed and must NEVER be tried again.
    default_exhausted: bool,
    /// True when the currently stored administrator passphrase failed authentication.
    configured_auth_failed: bool,
}

/// Tracks per-device Wi-Fi authentication failures to enforce single-attempt documented default
/// passphrases and avoid hammering printers with known-bad credentials.
#[derive(Debug, Default)]
pub struct WifiAuthTracker {
    entries: Mutex<HashMap<String, DeviceAuthEntry>>,
}

impl WifiAuthTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records an authentication failure for `device_key`.
    pub fn record_auth_failed(&self, device_key: &str, was_documented_default: bool) {
        let mut guard = self
            .entries
            .lock()
            .expect("wifi auth tracker lock poisoned");
        let entry = guard.entry(device_key.to_owned()).or_default();
        if was_documented_default {
            entry.default_exhausted = true;
        } else {
            entry.configured_auth_failed = true;
        }
    }

    /// Clears transient configured-credential failure status after a successful association.
    pub fn record_auth_succeeded(&self, device_key: &str) {
        let mut guard = self
            .entries
            .lock()
            .expect("wifi auth tracker lock poisoned");
        if let Some(entry) = guard.get_mut(device_key) {
            entry.configured_auth_failed = false;
        }
    }

    /// Resets `configured_auth_failed` when an administrator saves a new passphrase.
    pub fn on_credential_set(&self, device_key: &str) {
        let mut guard = self
            .entries
            .lock()
            .expect("wifi auth tracker lock poisoned");
        if let Some(entry) = guard.get_mut(device_key) {
            entry.configured_auth_failed = false;
        }
    }

    /// Resets `configured_auth_failed` when an administrator clears a stored passphrase while
    /// keeping `default_exhausted` intact so a previously failed default is never retried.
    pub fn on_credential_cleared(&self, device_key: &str) {
        let mut guard = self
            .entries
            .lock()
            .expect("wifi auth tracker lock poisoned");
        if let Some(entry) = guard.get_mut(device_key) {
            entry.configured_auth_failed = false;
        }
    }

    /// Returns `true` if the one-shot documented default passphrase already failed for `device_key`.
    pub fn is_default_exhausted(&self, device_key: &str) -> bool {
        self.entries
            .lock()
            .expect("wifi auth tracker lock poisoned")
            .get(device_key)
            .is_some_and(|e| e.default_exhausted)
    }

    /// Returns `true` if the currently stored administrator passphrase failed authentication.
    pub fn is_configured_auth_failed(&self, device_key: &str) -> bool {
        self.entries
            .lock()
            .expect("wifi auth tracker lock poisoned")
            .get(device_key)
            .is_some_and(|e| e.configured_auth_failed)
    }

    /// Clears all tracked auth states (used during uninstall/reset).
    pub fn clear_all(&self) {
        self.entries
            .lock()
            .expect("wifi auth tracker lock poisoned")
            .clear();
    }
}

/// Computes the reported [`WifiCredentialState`] for one discovered or configured Wi-Fi Direct device.
pub fn compute_credential_state(
    device_key: &str,
    ssid: &str,
    rule: Option<&CatalogWifiDirectRule>,
    security: WifiSecurityKind,
    secrets: &WifiSecretStore,
    auth_tracker: &WifiAuthTracker,
) -> WifiCredentialState {
    if is_open_network(rule, security) {
        return WifiCredentialState::NotRequired;
    }
    if secrets.has_for_ssid(device_key, ssid) {
        if auth_tracker.is_configured_auth_failed(device_key) {
            return WifiCredentialState::AuthFailed;
        }
        return WifiCredentialState::Configured;
    }
    if rule
        .and_then(|r| r.documented_default_passphrase(ssid))
        .is_some()
    {
        if auth_tracker.is_default_exhausted(device_key) {
            return WifiCredentialState::AuthFailed;
        }
        return WifiCredentialState::FactoryDefaultAvailable;
    }
    WifiCredentialState::Required
}

/// Resolves the passphrase to use for one Wi-Fi Direct connection attempt, strictly enforcing
/// single-attempt documented default passphrases and never retrying failed credentials.
pub fn resolve_passphrase(
    device_key: &str,
    ssid: &str,
    rule: Option<&CatalogWifiDirectRule>,
    security: WifiSecurityKind,
    secrets: &WifiSecretStore,
    auth_tracker: &WifiAuthTracker,
) -> WifiResult<PassphraseSource> {
    if is_open_network(rule, security) {
        return Ok(PassphraseSource::Open);
    }
    if let Some(stored) = secrets
        .get_for_ssid(device_key, ssid)
        .map_err(|err| WifiError::Io(err.to_string()))?
    {
        if auth_tracker.is_configured_auth_failed(device_key) {
            return Err(WifiError::AuthFailed(
                "已保存密码认证失败，请重新输入".into(),
            ));
        }
        return Ok(PassphraseSource::Configured(stored.passphrase));
    }
    if let Some(default_pw) = rule.and_then(|r| r.documented_default_passphrase(ssid)) {
        if auth_tracker.is_default_exhausted(device_key) {
            return Err(WifiError::AuthFailed(
                "出厂默认密码认证失败，请输入机身密码".into(),
            ));
        }
        return Ok(PassphraseSource::DocumentedDefaultOnce(
            SecretPassphrase::new(default_pw),
        ));
    }
    Err(WifiError::CredentialRequired)
}

fn is_open_network(rule: Option<&CatalogWifiDirectRule>, security: WifiSecurityKind) -> bool {
    match rule {
        Some(r) => !r.requires_passphrase(),
        None => security == WifiSecurityKind::Open,
    }
}
