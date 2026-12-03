//! Wi-Fi Direct (SoftAP) per-vendor network transfer execution plans attached to
//! [`crate::plans::TransportPlan`].

use crate::plans::{
    BrotherNotifyMode, ByteRange, EpsonCompletionMode, EpsonGroupPlan, default_brother_chunk_size,
    default_brother_invalidate, default_brother_print_timeout_ms, default_brother_ql2_chunk_size,
    default_brother_ql2_status_timeout_ms, default_brother_ql2_write_timeout_ms,
    default_brother_status_timeout_ms, default_epson_chunk_size,
    default_epson_completion_timeout_ms, default_epson_port_ready_timeout_ms, default_true,
};
use serde::{Deserialize, Serialize};

const fn default_raw_port() -> u16 {
    crate::catalog::DEFAULT_WIFI_DIRECT_TCP_PORT
}
const fn default_wifi_connect_timeout_ms() -> u64 {
    5_000
}
const fn default_wifi_snmp_timeout_ms() -> u64 {
    1_500
}
const fn default_wifi_write_timeout_ms() -> u64 {
    30_000
}
const fn default_epson_udp_timeout_ms() -> u64 {
    3_000
}

/// Brother P-touch (`brother_raster`) Wi-Fi Direct network transfer execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherWifiDirectPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_raw_port")]
    pub tcp_port: u16,
    #[serde(default = "default_true")]
    pub prefer_snmp: bool,
    #[serde(default = "default_brother_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_brother_invalidate")]
    pub invalidate_bytes: usize,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_wifi_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_wifi_snmp_timeout_ms")]
    pub snmp_timeout_ms: u64,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_wifi_write_timeout_ms")]
    pub write_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Brother QL (`brother_ql` / `ql-g`) Wi-Fi Direct network transfer execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherQlWifiDirectPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_raw_port")]
    pub tcp_port: u16,
    #[serde(default = "default_true")]
    pub prefer_snmp: bool,
    #[serde(default = "default_brother_chunk_size")]
    pub chunk_size: usize,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_wifi_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_wifi_snmp_timeout_ms")]
    pub snmp_timeout_ms: u64,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_wifi_write_timeout_ms")]
    pub write_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Brother QL2 (`brother_ql2` / `ql2-bson`) Wi-Fi Direct network transfer execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherQl2WifiDirectPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_raw_port")]
    pub tcp_port: u16,
    #[serde(default = "default_true")]
    pub prefer_snmp: bool,
    #[serde(default = "default_brother_ql2_chunk_size")]
    pub chunk_size: usize,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_wifi_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_wifi_snmp_timeout_ms")]
    pub snmp_timeout_ms: u64,
    #[serde(default = "default_brother_ql2_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_brother_ql2_write_timeout_ms")]
    pub write_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Brother TD / RJ (`brother_tdrj`) Wi-Fi Direct network transfer execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherTdRjWifiDirectPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_trailer: Option<ByteRange>,
    #[serde(default = "default_raw_port")]
    pub tcp_port: u16,
    #[serde(default = "default_true")]
    pub prefer_snmp: bool,
    #[serde(default = "default_brother_chunk_size")]
    pub chunk_size: usize,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_wifi_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_wifi_snmp_timeout_ms")]
    pub snmp_timeout_ms: u64,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_wifi_write_timeout_ms")]
    pub write_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Epson LabelWorks (`epson_labelworks`) Wi-Fi Direct (Simple AP) network transfer execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpsonWifiDirectPlan {
    pub groups: Vec<EpsonGroupPlan>,
    #[serde(default = "default_raw_port")]
    pub tcp_port: u16,
    #[serde(default = "default_raw_port")]
    pub udp_port: u16,
    #[serde(default = "default_epson_chunk_size")]
    pub chunk_size: usize,
    pub status_length: u8,
    pub use_ownership_lock: bool,
    pub completion_mode: EpsonCompletionMode,
    #[serde(default = "default_wifi_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_epson_udp_timeout_ms")]
    pub udp_timeout_ms: u64,
    #[serde(default = "default_epson_port_ready_timeout_ms")]
    pub port_ready_timeout_ms: u64,
    #[serde(default = "default_epson_completion_timeout_ms")]
    pub completion_timeout_ms: u64,
}
