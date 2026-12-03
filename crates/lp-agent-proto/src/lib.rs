//! Sans-I/O protocol types, endpoint addressing, hardware catalog schema, and lightweight
//! raw-status parsers shared between the local printer agent and the management platform.

pub mod capabilities;
pub mod catalog;
pub mod endpoint;
pub mod messages;
pub mod plans;
pub mod status;
pub mod status_fbpl;
pub mod status_ql2;
pub mod status_vc500w;
pub mod wifi;

pub use capabilities::{
    AdapterCapability, AgentCapabilities, TransportCapability, WifiDirectHostStatus,
};

pub use catalog::{
    ALLOWED_USB_VENDORS, AgentCatalog, CatalogBleProtocol, CatalogBleRule, CatalogBtClassicRule,
    CatalogModel, CatalogUsbRule, CatalogWifiDirectRule, DEFAULT_WIFI_DIRECT_TCP_PORT,
    USB_CLASS_MASS_STORAGE, USB_CLASS_PRINTER, VENDOR_BROTHER, VENDOR_EPSON, VENDOR_KSUN,
    WifiDirectDefaultPasswordPolicy, WifiDirectNetProtocol,
};
pub use endpoint::{
    AgentEndpoint, EndpointError, TransportKind, build_ble_device_key, build_usb_device_key,
    build_wifi_direct_device_key, serial_matches_loose,
};
pub use messages::{
    ActiveJobSnapshot, AgentDeviceEvent, AgentHello, AgentInventory, AgentSelectionSnapshot,
    AgentSelectionState, BrotherBlePlan, BrotherBtClassicPlan, BrotherFbplUsbPlan,
    BrotherNotifyMode, BrotherQl2UsbPlan, BrotherQl2WifiDirectPlan, BrotherQlUsbPlan,
    BrotherQlWifiDirectPlan, BrotherTdRjUsbPlan, BrotherTdRjWifiDirectPlan, BrotherUsbPlan,
    BrotherVc500wDispatchPlan, BrotherVc500wUsbPlan, BrotherWifiDirectPlan, ByteRange,
    DeviceCancelRequest, DeviceCancelResult, DeviceEventKind, DeviceProbeRequest,
    DeviceProbeResult, DeviceSettingsOp, DeviceSettingsRequest, DeviceSettingsResult,
    DeviceTapeFeedRequest, DeviceTapeFeedResult, EnrollRequest, EnrollResponse, Envelope,
    EpsonBlePlan, EpsonBtClassicPlan, EpsonBtStatusProtocol, EpsonCompletionMode,
    EpsonEp0Recipient, EpsonGroupPlan, EpsonUsbPlan, EpsonWifiDirectPlan, ErrorCode,
    ExpectedBrotherMedia, ExpectedBrotherQl2Media, ExpectedBrotherQlMedia,
    ExpectedBrotherTdRjMedia, ExpectedBrotherVc500wMedia, ExpectedEpsonMedia, ExpectedMedia,
    IdentificationConfidence, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
    MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, PlatformCancellationAck, PlatformWelcome,
    ProtocolErrorFrame, RawStatusFormat, RecentJobOutcome, ReportedDevice, ScannedWifiAp,
    SecretPassphrase, SelectedDeviceRef, SelectionCancellation, SettingChange, SettingValue,
    SettingWriteOutcome, SwitchEditorLiteRequest, SwitchEditorLiteResult, TransportPlan,
    WifiClearCredentialRequest, WifiClearCredentialResult, WifiCredentialState,
    WifiDirectDeviceMeta, WifiDisconnectRequest, WifiDisconnectResult, WifiScanRequest,
    WifiScanResult, WifiSecurityKind, WifiSetCredentialRequest, WifiSetCredentialResult,
    negotiate_version,
};
pub use status::{
    BrotherQlMediaKind, BrotherRawStatus, EpsonRawStatus, EpsonStatusLayoutKind,
    FBPL_EXTENDED_STATUS_LEN, FbplExtendedRawStatus, FbplMessageState, MAX_FBPL_MODEL_REPLY_BYTES,
    QL2_DC1_BSON_DOC_LEN, QL2_DC1_CMD1, QL2_DC1_CMD2, QL2_DC1_HEADER_LEN, QL2_DC1_MAX_PAYLOAD_LEN,
    QL2_DC1_RESPONSE_LEN, QL2_DC1_RESULT_ERROR, QL2_DC1_RESULT_OK, QL2_INVALIDATE_BYTES,
    QL2_MEDIA_CHIP_REQUEST, QL2_SERIES_CODE, Ql2Dc1Header, StatusParseError,
    epson_bdc_st2_frame_len, parse_brother_status, parse_epson_ascii_bdc_st, parse_epson_bdc_st2,
    parse_epson_status, parse_epson_status_by_len, parse_fbpl_extended_status,
    parse_fbpl_model_reply, parse_ql2_dc1_header, ql2_cancel_command,
};
pub use status_vc500w::{
    VC500W_MAX_ACK_HEADER_BYTES, VC500W_MAX_READ_PAYLOAD_BYTES, VC500W_REQUEST_CONFIG_XML,
    VC500W_REQUEST_STATUS_XML, Vc500wRawAck, Vc500wRawConfig, Vc500wRawStatus, parse_vc500w_ack,
    parse_vc500w_config_summary, parse_vc500w_status_summary, vc500w_find_status_end,
    vc500w_is_frame_separator, vc500w_matches_model_name,
};

/// Current protocol version spoken by `agent-ws/v1`.
pub const PROTOCOL_VERSION: u32 = 1;
/// Lowest protocol version supported by this crate.
pub const MIN_PROTOCOL_VERSION: u32 = 1;
/// WebSocket subprotocol name for agent connections.
pub const WS_SUBPROTOCOL: &str = "agent-ws/v1";
/// Maximum job payload size accepted by the agent (matches platform limit: 10 MiB).
pub const MAX_PAYLOAD_BYTES: usize = 10 * 1024 * 1024;
/// Default heartbeat interval in seconds.
pub const DEFAULT_HEARTBEAT_SECS: u64 = 20;
/// Default idle timeout in seconds before considering an agent offline.
pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 45;
