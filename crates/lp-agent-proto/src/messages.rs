//! `agent-ws/v1` WebSocket control messages, enrollment DTOs, error codes, and version negotiation.

pub use crate::plans::{
    BrotherBlePlan, BrotherBtClassicPlan, BrotherFbplUsbPlan, BrotherNotifyMode, BrotherQl2UsbPlan,
    BrotherQl2WifiDirectPlan, BrotherQlUsbPlan, BrotherQlWifiDirectPlan, BrotherTdRjUsbPlan,
    BrotherTdRjWifiDirectPlan, BrotherUsbPlan, BrotherVc500wDispatchPlan, BrotherVc500wUsbPlan,
    BrotherWifiDirectPlan, ByteRange, EpsonBlePlan, EpsonBtClassicPlan, EpsonBtStatusProtocol,
    EpsonCompletionMode, EpsonEp0Recipient, EpsonGroupPlan, EpsonUsbPlan, EpsonWifiDirectPlan,
    ExpectedBrotherMedia, ExpectedBrotherQl2Media, ExpectedBrotherQlMedia,
    ExpectedBrotherTdRjMedia, ExpectedBrotherVc500wMedia, ExpectedEpsonMedia, ExpectedMedia,
    TransportPlan,
};
pub use crate::wifi::{
    PROTOCOL_FEATURE_WIFI_DIRECT, ScannedWifiAp, SecretPassphrase, WifiClearCredentialRequest,
    WifiClearCredentialResult, WifiCredentialState, WifiDirectDeviceMeta, WifiDisconnectRequest,
    WifiDisconnectResult, WifiScanRequest, WifiScanResult, WifiSecurityKind,
    WifiSetCredentialRequest, WifiSetCredentialResult,
};
use crate::{capabilities::AgentCapabilities, endpoint::TransportKind};
use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

/// Unified JSON envelope for every `agent-ws/v1` text frame.
///
/// Serialized shape:
/// `{ "v": 1, "req_id": "...", "ts": 1796000000, "type": "agent.hello", "body": { ... } }`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub v: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub req_id: Option<String>,
    pub ts: i64,
    #[serde(flatten)]
    pub payload: MessageBody,
}

impl Envelope {
    pub fn new(req_id: Option<String>, ts: i64, payload: MessageBody) -> Self {
        Self {
            v: crate::PROTOCOL_VERSION,
            req_id,
            ts,
            payload,
        }
    }
}

/// Typed `agent-ws/v1` message payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "body")]
pub enum MessageBody {
    #[serde(rename = "agent.hello")]
    AgentHello(AgentHello),
    #[serde(rename = "platform.welcome")]
    PlatformWelcome(PlatformWelcome),
    #[serde(rename = "error")]
    Error(ProtocolErrorFrame),

    #[serde(rename = "agent.inventory")]
    AgentInventory(AgentInventory),
    #[serde(rename = "agent.selection_snapshot")]
    AgentSelectionSnapshot(AgentSelectionSnapshot),
    #[serde(rename = "platform.cancellation_ack")]
    PlatformCancellationAck(PlatformCancellationAck),
    #[serde(rename = "agent.device_event")]
    AgentDeviceEvent(AgentDeviceEvent),
    #[serde(rename = "agent.capabilities")]
    AgentCapabilities(AgentCapabilities),

    #[serde(rename = "device.probe")]
    DeviceProbe(DeviceProbeRequest),
    #[serde(rename = "device.probe_result")]
    DeviceProbeResult(DeviceProbeResult),

    #[serde(rename = "job.dispatch")]
    JobDispatch(JobDispatch),
    #[serde(rename = "job.progress")]
    JobProgress(JobProgress),
    #[serde(rename = "job.result")]
    JobResult(JobResult),

    #[serde(rename = "device.tape_feed")]
    DeviceTapeFeed(DeviceTapeFeedRequest),
    #[serde(rename = "device.tape_feed_result")]
    DeviceTapeFeedResult(DeviceTapeFeedResult),

    #[serde(rename = "device.settings")]
    DeviceSettings(DeviceSettingsRequest),
    #[serde(rename = "device.settings_result")]
    DeviceSettingsResult(DeviceSettingsResult),

    #[serde(rename = "device.switch_editor_lite")]
    DeviceSwitchEditorLite(SwitchEditorLiteRequest),
    #[serde(rename = "device.switch_editor_lite_result")]
    DeviceSwitchEditorLiteResult(SwitchEditorLiteResult),

    #[serde(rename = "device.cancel")]
    DeviceCancel(DeviceCancelRequest),
    #[serde(rename = "device.cancel_result")]
    DeviceCancelResult(DeviceCancelResult),

    #[serde(rename = "agent.uninstall")]
    AgentUninstall(AgentUninstallRequest),
    #[serde(rename = "agent.uninstall_result")]
    AgentUninstallResult(AgentUninstallResult),

    #[serde(rename = "wifi.set_credential")]
    WifiSetCredential(WifiSetCredentialRequest),
    #[serde(rename = "wifi.set_credential_result")]
    WifiSetCredentialResult(WifiSetCredentialResult),

    #[serde(rename = "wifi.clear_credential")]
    WifiClearCredential(WifiClearCredentialRequest),
    #[serde(rename = "wifi.clear_credential_result")]
    WifiClearCredentialResult(WifiClearCredentialResult),

    #[serde(rename = "wifi.scan")]
    WifiScan(WifiScanRequest),
    #[serde(rename = "wifi.scan_result")]
    WifiScanResult(WifiScanResult),

    #[serde(rename = "wifi.disconnect")]
    WifiDisconnect(WifiDisconnectRequest),
    #[serde(rename = "wifi.disconnect_result")]
    WifiDisconnectResult(WifiDisconnectResult),
}

/// Canonical machine-readable error codes shared by agent and platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    ProtocolUnsupported,
    Unauthorized,
    InvalidRequest,
    DeviceNotFound,
    DeviceNotWhitelisted,
    /// Device is not in the agent's locally selected reporting list.
    DeviceNotSelected,
    DeviceBusyPrinting,
    DeviceBusyExternal,
    /// Agent concurrency capacity for the target transport/adapter/total is currently full.
    AgentBusy,
    DeviceDetached,
    DeviceTimeout,
    DeviceIoError,
    DeviceErrorState,
    MediaChanged,
    ModelMismatch,
    PayloadInvalid,
    PayloadTooLarge,
    PayloadChecksumMismatch,
    EditorLiteActive,
    UnsupportedOperation,
    InternalError,
    /// The platform removed this agent; it must stop reconnecting and remove itself from the host.
    AgentRemoved,
    /// Wi-Fi Direct authentication failed (wrong passphrase or 4-way handshake failure).
    WifiAuthFailed,
    /// Agent host has no eligible dedicated secondary Wi-Fi adapter.
    WifiNoDedicatedNic,
    /// OS location privacy policy or network-control policy denied Wi-Fi access.
    WifiPermissionDenied,
    /// Secondary Wi-Fi lease has an unresolvable IP conflict with the primary uplink.
    WifiSubnetConflict,
}

/// Negotiates the highest mutually supported protocol version.
pub fn negotiate_version(
    agent_min: u32,
    agent_max: u32,
    platform_min: u32,
    platform_max: u32,
) -> Result<u32, ErrorCode> {
    if agent_min == 0 || platform_min == 0 || agent_min > agent_max || platform_min > platform_max {
        return Err(ErrorCode::ProtocolUnsupported);
    }
    let lo = agent_min.max(platform_min);
    let hi = agent_max.min(platform_max);
    if lo <= hi {
        Ok(hi)
    } else {
        Err(ErrorCode::ProtocolUnsupported)
    }
}

#[path = "selection_state.rs"]
mod selection_state;

pub use self::selection_state::{
    AgentSelectionSnapshot, AgentSelectionState, PlatformCancellationAck, SelectedDeviceRef,
    SelectionCancellation,
};

/// First frame sent by the agent after WebSocket connection establishment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentHello {
    pub protocol_version: u32,
    pub min_protocol_version: u32,
    pub agent_version: String,
    pub os: String,
    pub arch: String,
    pub hostname: String,
    pub transports: Vec<TransportKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_jobs: Vec<ActiveJobSnapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_outcomes: Vec<RecentJobOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<AgentCapabilities>,
    /// Protocol feature tokens supported by this agent (e.g. `["wifi_direct"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported_features: Vec<String>,
}

impl AgentHello {
    /// Returns whether this agent declared support for `feature`.
    pub fn supports_feature(&self, feature: &str) -> bool {
        self.supported_features.iter().any(|f| f == feature)
    }
}

/// Snapshot of a job still executing on the agent when reconnecting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveJobSnapshot {
    pub job_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device_key: String,
    pub phase: JobPhase,
    pub confirmed_pages: usize,
    pub transmitted_pages: usize,
    pub total_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<TransportKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter_id: Option<String>,
}

/// Hardware outcome observed while the agent was disconnected from the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentJobOutcome {
    pub job_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<TransportKind>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device_key: String,
    pub outcome: JobOutcome,
    pub confirmed_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transmitted_pages: Option<usize>,
    pub total_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_raw_status_b64: Option<String>,
    pub finished_at: i64,
}

/// Handshake response sent by the platform after verifying version and token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformWelcome {
    pub negotiated_version: u32,
    pub agent_id: String,
    pub heartbeat_secs: u64,
    pub idle_timeout_secs: u64,
    pub catalog_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_recommended_agent_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_agent_version: Option<String>,
    /// Optional protocol features activated by the platform for this session (e.g. `["wifi_direct"]`).
    /// Older platforms omit this field; agents must not emit `TransportKind::WifiDirect` frames or
    /// inventory entries unless `"wifi_direct"` is echoed here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

impl PlatformWelcome {
    /// Returns whether the platform activated `feature` for this session.
    pub fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

/// Protocol-level error frame (e.g. version mismatch or malformed frame).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolErrorFrame {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default)]
    pub retryable: bool,
}

/// Confidence level of the agent's local model identification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentificationConfidence {
    /// Confirmed by exact `MDL:` match or status `(series_code, model_code)`.
    Confirmed,
    /// Candidate inferred from a unique PID pending live status confirmation.
    Candidate,
    /// Detected as Brother Editor Lite (USB Mass Storage) mode.
    EditorLite,
}

/// Whitelisted device reported by the agent to the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedDevice {
    pub device_key: String,
    pub transport: TransportKind,
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vid: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ieee1284_mfg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ieee1284_mdl: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_path: Option<String>,
    /// Optional local host adapter/controller identifier (for example BlueZ `hci0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location_warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_family: Option<String>,
    #[serde(default)]
    pub editor_lite: bool,
    pub identification_confidence: IdentificationConfidence,
    /// Optional Wi-Fi Direct metadata when `transport == TransportKind::WifiDirect`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_direct: Option<WifiDirectDeviceMeta>,
}

/// Full inventory snapshot of whitelisted devices attached to the agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInventory {
    pub devices: Vec<ReportedDevice>,
}

/// Hotplug transition reported by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceEventKind {
    Attached,
    Detached,
    Updated,
}

/// Incremental hotplug event pushed by the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDeviceEvent {
    pub kind: DeviceEventKind,
    pub device_key: String,
    pub transport: TransportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<ReportedDevice>,
}

/// Format of the opaque raw status bytes returned by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RawStatusFormat {
    Brother32b,
    EpsonBinary8b,
    EpsonBinary12b,
    EpsonBinary20b,
    EpsonBinary22b,
    EpsonBinary78b,
    /// Fixed 64-byte ASCII `@BDC ST` frame from Epson Gen1 Bluetooth Classic (`Q`).
    EpsonAsciiBdcSt,
    /// Dynamic `@BDC ST2\r\n` + LE16 length-prefixed frame from Epson Gen2 Bluetooth Classic (`I`).
    EpsonBdcSt2,
    /// Fixed 8-byte `<STX>[b1..b4]<ETX><CR><LF>` extended status frame from Brother FBPL (`<ESC>!S`).
    BrotherFbpl8b,
    /// Brother VC-500W XML snapshot (`<config.xml>\0<status.xml>` for probes, or `<status.xml>` for updates).
    BrotherVc500wXml,
}

/// Read-only status probe request from platform to agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProbeRequest {
    pub device_key: String,
    pub transport: TransportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// When `true` (used by background 15 s polling), the agent must not switch Wi-Fi SSIDs and
    /// returns immediately if not already connected to this printer.
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_connect: bool,
}

/// Read-only status probe response carrying untouched raw status bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProbeResult {
    pub device_key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_status_b64: Option<String>,
    /// Optional raw DC1 media-chip response frame (for example QL2 159-byte DC1 + BSON reply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_media_chip_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_format: Option<RawStatusFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_code: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_code: Option<u8>,
    #[serde(default)]
    pub editor_lite: bool,
    pub observed_at: i64,
}

/// Platform -> Agent job dispatch command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobDispatch {
    pub job_id: String,
    pub device_key: String,
    pub transport: TransportKind,
    pub adapter: String,
    pub model: String,
    pub payload_url: String,
    pub payload_ticket: String,
    pub payload_sha256: String,
    pub payload_bytes: usize,
    pub total_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_media: Option<ExpectedMedia>,
    pub transport_plan: TransportPlan,
}

/// Execution phase reported via [`JobProgress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobPhase {
    PayloadFetched,
    PreCheckPassed,
    WritingStarted,
    PageConfirmed,
    GroupConfirmed,
    WaitingHardware,
}

/// Agent -> Platform real-time job progress update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobProgress {
    pub job_id: String,
    pub device_key: String,
    pub phase: JobPhase,
    pub confirmed_pages: usize,
    pub transmitted_pages: usize,
    pub total_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_status_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Terminal outcome of a dispatched job, mapping 1:1 to platform `PrintFailure` / completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOutcome {
    /// All pages/groups confirmed complete by the printer.
    Completed,
    /// Rejected before any print byte or mode mutation reached the printer.
    PreStartFailed,
    /// Error/timeout/disconnect occurred after writing began; platform must move to `needs_review`.
    Uncertain,
}

/// Agent -> Platform terminal job result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobResult {
    pub job_id: String,
    pub device_key: String,
    pub outcome: JobOutcome,
    /// True when `outcome == PreStartFailed` due to a transient busy state.
    #[serde(default)]
    pub busy: bool,
    pub confirmed_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transmitted_pages: Option<usize>,
    pub total_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_raw_status_b64: Option<String>,
}

/// Epson tape feed / feed-and-cut command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceTapeFeedRequest {
    pub device_key: String,
    pub transport: TransportKind,
    pub model: String,
    pub cut: bool,
    pub status_length: u8,
    pub use_ownership_lock: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ep0_recipient: Option<EpsonEp0Recipient>,
}

/// Result of [`DeviceTapeFeedRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceTapeFeedResult {
    pub device_key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_raw_status_b64: Option<String>,
}

/// One device setting write item (item_id + target 1-byte value).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingChange {
    pub item_id: u16,
    pub value: u8,
}

/// One device setting read value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingValue {
    pub item_id: u16,
    pub value: u8,
}

/// Audit record for one written setting item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingWriteOutcome {
    pub item_id: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<u8>,
    pub requested: u8,
    pub value: u8,
}

/// Read or write operation on persistent Epson device settings (`U`/`f`/`w`/`CF;`/`CR;`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DeviceSettingsOp {
    Read { items: Vec<u16> },
    Write { changes: Vec<SettingChange> },
}

/// Platform -> Agent persistent device settings request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSettingsRequest {
    pub device_key: String,
    pub transport: TransportKind,
    pub model: String,
    pub status_length: u8,
    pub use_ownership_lock: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ep0_recipient: Option<EpsonEp0Recipient>,
    pub op: DeviceSettingsOp,
}

/// Result of [`DeviceSettingsRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSettingsResult {
    pub device_key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<SettingValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writes: Vec<SettingWriteOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_raw_status_b64: Option<String>,
}

/// Request to switch a Brother device out of Editor Lite (USB Mass Storage) mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchEditorLiteRequest {
    pub device_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// Result of [`SwitchEditorLiteRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchEditorLiteResult {
    pub device_key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_device_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Platform -> Agent device cancel command (e.g. Brother QL2 `661 * 0x00 + ESC i CAN`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCancelRequest {
    pub device_key: String,
    pub transport: TransportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// Result of [`DeviceCancelRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCancelResult {
    pub device_key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Platform request asking the agent to remove itself from the host: stop and unregister its
/// background service, then delete its program files, credentials and local state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentUninstallRequest {}

/// Reply to [`AgentUninstallRequest`], sent before the agent starts removing itself.
/// When `accepted` is true the agent closes the connection afterwards and never reconnects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentUninstallResult {
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// HTTP body for `POST /api/agents/enroll`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrollRequest {
    pub pair_code: String,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub agent_version: String,
    pub transports: Vec<TransportKind>,
}

/// HTTP response from `POST /api/agents/enroll`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrollResponse {
    pub agent_id: String,
    pub agent_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_hash: Option<String>,
}

#[cfg(test)]
#[path = "messages_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "wifi_direct_tests.rs"]
mod wifi_direct_tests;
