//! Wi-Fi Direct (SoftAP) control frames, device metadata, and secret passphrase wrapper shared
//! between the local printer agent and the management platform under `agent-ws/v1`.

use crate::{
    capabilities::WifiDirectHostStatus,
    messages::{ErrorCode, ReportedDevice},
};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    sync::atomic::{Ordering, compiler_fence},
};

/// Feature token exchanged via `AgentHello.supported_features` / `PlatformWelcome.features` to
/// enable `TransportKind::WifiDirect` and `wifi.*` messages while keeping `PROTOCOL_VERSION = 1`.
pub const PROTOCOL_FEATURE_WIFI_DIRECT: &str = "wifi_direct";

/// Redacted, zero-on-drop wrapper for a Wi-Fi passphrase transmitted over `agent-ws/v1`.
///
/// Serializes transparently as a JSON string on the wire, always formats as `"[REDACTED]"` in
/// `Debug`, and overwrites its heap buffer with zeros on `Drop`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretPassphrase(String);

impl SecretPassphrase {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl From<String> for SecretPassphrase {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretPassphrase {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Debug for SecretPassphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl Drop for SecretPassphrase {
    fn drop(&mut self) {
        // SAFETY: During `Drop`, `self` has exclusive access to the `String` buffer. Writing `0u8`
        // preserves valid UTF-8 before `String`'s own destructor releases the allocation.
        unsafe {
            let bytes = self.0.as_bytes_mut();
            for byte in bytes.iter_mut() {
                std::ptr::write_volatile(byte, 0);
            }
        }
        compiler_fence(Ordering::SeqCst);
    }
}

/// Wireless security mode observed on a printer SoftAP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiSecurityKind {
    Open,
    Wpa2Psk,
    Unknown,
}

/// Credential readiness state for a Wi-Fi Direct printer reported by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiCredentialState {
    /// Open AP requiring no passphrase.
    NotRequired,
    /// Model has a documented factory default passphrase that has not yet failed.
    FactoryDefaultAvailable,
    /// User-supplied passphrase is stored locally on the agent.
    Configured,
    /// Passphrase must be supplied by an administrator before connecting.
    Required,
    /// Last association attempt failed authentication; administrator must update the password.
    AuthFailed,
}

/// Runtime Wi-Fi Direct metadata attached to a [`ReportedDevice`] when `transport == WifiDirect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiDirectDeviceMeta {
    pub ssid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bssid: Option<String>,
    /// Signal quality percentage (`0..=100`), when reported by the OS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_percent: Option<u8>,
    pub security: WifiSecurityKind,
    pub credential_state: WifiCredentialState,
    /// Whether a secondary Wi-Fi adapter on the agent is currently associated with this printer.
    #[serde(default)]
    pub connected: bool,
    /// Whether this entry refers to an administrator-authorized custom/renamed SSID.
    #[serde(default)]
    pub custom_ssid: bool,
}

/// Raw Wi-Fi access point observed during a scan (used for unrecognized custom SSIDs in
/// `wifi.scan_result` and by the agent's Wi-Fi Direct backend).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedWifiAp {
    pub ssid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bssid: Option<String>,
    /// Signal quality percentage (`0..=100`), when reported by the OS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_percent: Option<u8>,
    pub security: WifiSecurityKind,
}

/// Platform -> Agent request to store (and optionally verify) a Wi-Fi Direct passphrase locally.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiSetCredentialRequest {
    pub device_key: String,
    pub ssid: String,
    pub password: SecretPassphrase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub verify: bool,
}

/// Agent -> Platform reply to [`WifiSetCredentialRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiSetCredentialResult {
    pub device_key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_state: Option<WifiCredentialState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Platform -> Agent request to delete a locally stored Wi-Fi Direct passphrase and disconnect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiClearCredentialRequest {
    pub device_key: String,
    pub ssid: String,
}

/// Agent -> Platform reply to [`WifiClearCredentialRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiClearCredentialResult {
    pub device_key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Platform -> Agent request to trigger an on-demand Wi-Fi Direct scan on eligible secondary NICs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiScanRequest {
    #[serde(default)]
    pub include_unrecognized: bool,
}

/// Agent -> Platform reply to [`WifiScanRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiScanResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<ReportedDevice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unrecognized_ssids: Vec<ScannedWifiAp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_status: Option<WifiDirectHostStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Platform -> Agent request to release an idle sticky Wi-Fi Direct connection for one device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiDisconnectRequest {
    pub device_key: String,
    pub ssid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter_id: Option<String>,
}

/// Agent -> Platform reply to [`WifiDisconnectRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiDisconnectResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}
