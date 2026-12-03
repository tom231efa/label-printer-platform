//! Wi-Fi Direct transport plan builders, background-polling suppression helpers, and canonical
//! short Chinese error messages shared across probe, print, maintenance, and admin APIs.

use crate::{
    AppState,
    agent::{channels, wifi_direct_identifier},
    model::Printer,
    models,
    protocol::{brother_ql::QlModel, brother_ql2::Ql2Model, brother_tdrj::TdRjModel},
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherQl2WifiDirectPlan, BrotherQlWifiDirectPlan,
    BrotherTdRjWifiDirectPlan, BrotherWifiDirectPlan, ByteRange, DEFAULT_WIFI_DIRECT_TCP_PORT,
    EpsonCompletionMode, EpsonGroupPlan, EpsonWifiDirectPlan, ErrorCode, TransportKind,
    TransportPlan, WifiDirectHostStatus,
};
use std::{fmt, time::Duration};

/// RPC timeout for Wi-Fi Direct probes (25 s connection + identity budget plus 5 s margin).
pub(crate) const WIFI_DIRECT_PROBE_RPC_TIMEOUT: Duration = Duration::from_secs(30);
/// Per-request timeout hint sent in `DeviceProbeRequest.timeout_ms` for Wi-Fi Direct devices.
pub(crate) const WIFI_DIRECT_PROBE_TIMEOUT_MS: u64 = 25_000;
/// Minimum interval between background status refreshes while a Wi-Fi Direct device is already
/// associated in sticky-idle state.
pub(crate) const WIFI_DIRECT_CONNECTED_POLL_INTERVAL_SECS: u64 = 30;
/// RPC timeout for Wi-Fi Direct maintenance operations (tape feed / settings / cancel).
pub(crate) const WIFI_DIRECT_FEED_RPC_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const WIFI_DIRECT_SETTINGS_RPC_TIMEOUT: Duration = Duration::from_secs(45);
pub(crate) const WIFI_DIRECT_CANCEL_RPC_TIMEOUT: Duration = Duration::from_secs(30);

/// Marker error indicating that a `no_connect = true` background probe raced with an idle Wi-Fi
/// Direct disconnect while the printer AP is still visible. Callers skip updating status so cached
/// state is preserved instead of marking the printer offline.
#[derive(Debug)]
pub struct WifiDirectNotConnectedSkip;

impl fmt::Display for WifiDirectNotConnectedSkip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("直连未关联，跳过后台轮询")
    }
}

impl std::error::Error for WifiDirectNotConnectedSkip {}

/// Returns `true` when `err` (or any cause in its chain) is [`WifiDirectNotConnectedSkip`].
pub fn is_wifi_direct_not_connected_skip(err: &anyhow::Error) -> bool {
    err.chain()
        .any(|c| c.downcast_ref::<WifiDirectNotConnectedSkip>().is_some())
}

/// Returns `true` when `printer`'s currently active channel is `WifiDirect` and the agent is not
/// currently associated with that SoftAP (`connected == false`).
pub fn is_wifi_direct_disconnected(state: &AppState, printer: &Printer) -> bool {
    if !printer.config.endpoint.starts_with("agent://") {
        return false;
    }
    let Ok(ch) = channels::resolve_channel(state, printer) else {
        return false;
    };
    ch.transport == TransportKind::WifiDirect
        && !state
            .agents
            .is_wifi_direct_connected(&ch.agent_id, &ch.device_key)
}

/// Returns `true` when the 15 s background device monitor must skip probing `printer`:
/// - Active channel is `WifiDirect` and not currently associated (`connected == false`) -> always
///   skip so background polling never triggers a Wi-Fi network switch.
/// - Active channel is `WifiDirect` and currently associated (`connected == true`) -> throttle
///   background refreshes to at most once every 30 s.
pub fn should_skip_background_poll(state: &AppState, printer: &Printer) -> bool {
    if !printer.config.endpoint.starts_with("agent://") {
        return false;
    }
    let Ok(ch) = channels::resolve_channel(state, printer) else {
        return false;
    };
    if ch.transport != TransportKind::WifiDirect {
        return false;
    }
    if !state
        .agents
        .is_wifi_direct_connected(&ch.agent_id, &ch.device_key)
    {
        return true;
    }
    let snap = state.polling.snapshot_for(printer);
    snap.last_probe_age_seconds
        .is_some_and(|age| age < WIFI_DIRECT_CONNECTED_POLL_INTERVAL_SECS)
}

/// Maps Wi-Fi Direct protocol error codes and host statuses to concise user-facing Chinese text
/// without technical details.
///
/// Host status is consulted only when `code` is `None`, `WifiPermissionDenied`, or
/// `WifiNoDedicatedNic` (distinguishing `UserWifiBusy` from missing secondary hardware). All
/// other protocol error codes preserve their own meaning regardless of host status.
pub fn wifi_direct_error_text(
    code: Option<ErrorCode>,
    host_status: Option<WifiDirectHostStatus>,
) -> Option<&'static str> {
    match code {
        Some(ErrorCode::WifiAuthFailed) => Some("连接密码错误"),
        Some(ErrorCode::WifiNoDedicatedNic) => Some(match host_status {
            Some(WifiDirectHostStatus::UserWifiBusy) => "无线网卡已被占用",
            Some(WifiDirectHostStatus::WirelessUplinkDisabled) => "仅无线上网，直连已关闭",
            Some(WifiDirectHostStatus::UplinkUnknown) => "无法确认联网方式",
            _ => "直连需独立无线网卡",
        }),
        Some(ErrorCode::WifiPermissionDenied) => Some(
            if host_status == Some(WifiDirectHostStatus::LocationPermissionDenied) {
                "需开启系统位置权限"
            } else {
                "代理缺少网络权限"
            },
        ),
        Some(ErrorCode::WifiSubnetConflict) => Some("网络地址冲突"),
        None => match host_status {
            Some(WifiDirectHostStatus::NoDedicatedNic) => Some("直连需独立无线网卡"),
            Some(WifiDirectHostStatus::UserWifiBusy) => Some("无线网卡已被占用"),
            Some(WifiDirectHostStatus::LocationPermissionDenied) => Some("需开启系统位置权限"),
            Some(WifiDirectHostStatus::PermissionDenied) => Some("代理缺少网络权限"),
            Some(WifiDirectHostStatus::WirelessUplinkDisabled) => Some("仅无线上网，直连已关闭"),
            Some(WifiDirectHostStatus::UplinkUnknown) => Some("无法确认联网方式"),
            Some(WifiDirectHostStatus::NmUnavailable | WifiDirectHostStatus::Unsupported) => {
                Some("该代理不支持无线直连")
            }
            Some(WifiDirectHostStatus::Ready) | None => None,
        },
        Some(_) => None,
    }
}

fn wifi_direct_tcp_port(adapter: &str, model_name: &str) -> u16 {
    models::find(adapter, model_name)
        .and_then(wifi_direct_identifier)
        .map(|wd| wd.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT)
}

/// Builds a [`TransportPlan::BrotherWifiDirect`] for a Brother P-touch (`brother_raster`) job.
pub(crate) fn brother_wifi_direct_plan(
    printer: &Printer,
    pages: Vec<ByteRange>,
    invalidate_bytes: usize,
) -> TransportPlan {
    TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
        pages,
        tcp_port: wifi_direct_tcp_port(&printer.config.adapter, &printer.config.model),
        prefer_snmp: true,
        chunk_size: 10_000,
        invalidate_bytes,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        connect_timeout_ms: 5_000,
        snmp_timeout_ms: 1_500,
        status_timeout_ms: 15_000,
        write_timeout_ms: 30_000,
        print_timeout_ms: 150_000,
    })
}

/// Builds a [`TransportPlan::BrotherQlWifiDirect`] for a Brother QL (`brother_ql`) job.
pub(crate) fn brother_ql_wifi_direct_plan(ql: &QlModel, pages: Vec<ByteRange>) -> TransportPlan {
    let tcp_port = ql
        .agent_identifiers
        .wifi_direct
        .map(|wd| wd.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);
    TransportPlan::BrotherQlWifiDirect(BrotherQlWifiDirectPlan {
        pages,
        tcp_port,
        prefer_snmp: true,
        chunk_size: 10_000,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        connect_timeout_ms: 5_000,
        snmp_timeout_ms: 1_500,
        status_timeout_ms: 15_000,
        write_timeout_ms: 30_000,
        print_timeout_ms: 150_000,
    })
}

/// Builds a [`TransportPlan::BrotherQl2WifiDirect`] for a Brother QL2 (`brother_ql2`) job.
pub(crate) fn brother_ql2_wifi_direct_plan(ql2: &Ql2Model, pages: Vec<ByteRange>) -> TransportPlan {
    let tcp_port = ql2
        .agent_identifiers
        .wifi_direct
        .map(|wd| wd.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);
    TransportPlan::BrotherQl2WifiDirect(BrotherQl2WifiDirectPlan {
        pages,
        tcp_port,
        prefer_snmp: true,
        chunk_size: 10_240,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        connect_timeout_ms: 5_000,
        snmp_timeout_ms: 1_500,
        status_timeout_ms: 10_000,
        write_timeout_ms: 60_000,
        print_timeout_ms: 150_000,
    })
}

/// Builds a [`TransportPlan::BrotherTdRjWifiDirect`] for a Brother TD / RJ (`brother_tdrj`) job.
pub(crate) fn brother_tdrj_wifi_direct_plan(
    model: &TdRjModel,
    pages: Vec<ByteRange>,
    job_trailer: Option<ByteRange>,
) -> TransportPlan {
    let tcp_port = model
        .identifiers
        .wifi_direct
        .map(|wd| wd.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);
    TransportPlan::BrotherTdRjWifiDirect(BrotherTdRjWifiDirectPlan {
        pages,
        job_trailer,
        tcp_port,
        prefer_snmp: true,
        chunk_size: 10_000,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        connect_timeout_ms: 5_000,
        snmp_timeout_ms: 1_500,
        status_timeout_ms: 15_000,
        write_timeout_ms: 30_000,
        print_timeout_ms: 150_000,
    })
}

/// Builds a [`TransportPlan::EpsonWifiDirect`] for an Epson LabelWorks Simple AP job.
pub(crate) fn epson_wifi_direct_plan(
    model_name: &str,
    groups: Vec<EpsonGroupPlan>,
    status_length: u8,
) -> TransportPlan {
    let tcp_port = wifi_direct_tcp_port(models::ADAPTER_EPSON_LABELWORKS, model_name);
    let uses_lock = matches!(status_length, 20 | 22 | 78);
    TransportPlan::EpsonWifiDirect(EpsonWifiDirectPlan {
        groups,
        tcp_port,
        udp_port: DEFAULT_WIFI_DIRECT_TCP_PORT,
        chunk_size: 8_192,
        status_length,
        use_ownership_lock: uses_lock,
        completion_mode: if uses_lock {
            EpsonCompletionMode::PageCounter
        } else {
            EpsonCompletionMode::StatusMotionOnly
        },
        connect_timeout_ms: 5_000,
        udp_timeout_ms: 3_000,
        port_ready_timeout_ms: 10_000,
        completion_timeout_ms: 120_000,
    })
}

#[cfg(test)]
mod tests {
    use super::wifi_direct_error_text;
    use crate::agent::transport::short_error_text;
    use lp_agent_proto::{ErrorCode, WifiDirectHostStatus};

    #[test]
    fn short_error_text_delegates_wifi_host_status_consistently() {
        assert_eq!(
            short_error_text(
                Some(ErrorCode::WifiNoDedicatedNic),
                Some("raw"),
                Some(WifiDirectHostStatus::UserWifiBusy),
            ),
            "无线网卡已被占用"
        );
        assert_eq!(
            short_error_text(
                Some(ErrorCode::WifiNoDedicatedNic),
                Some("raw"),
                Some(WifiDirectHostStatus::NoDedicatedNic),
            ),
            "直连需独立无线网卡"
        );
        assert_eq!(
            short_error_text(
                Some(ErrorCode::WifiPermissionDenied),
                Some("raw"),
                Some(WifiDirectHostStatus::LocationPermissionDenied),
            ),
            "需开启系统位置权限"
        );
        assert_eq!(
            short_error_text(
                Some(ErrorCode::WifiPermissionDenied),
                Some("raw"),
                Some(WifiDirectHostStatus::PermissionDenied),
            ),
            "代理缺少网络权限"
        );
        assert_eq!(
            short_error_text(
                Some(ErrorCode::DeviceNotFound),
                None,
                Some(WifiDirectHostStatus::UserWifiBusy),
            ),
            "设备未连接"
        );
        assert_eq!(short_error_text(None, Some("纸带卡纸"), None), "纸带卡纸");
        assert_eq!(
            short_error_text(
                Some(ErrorCode::DeviceErrorState),
                Some("收到未知状态类型 0x7F"),
                None,
            ),
            "未知状态"
        );
        assert_eq!(
            short_error_text(
                Some(ErrorCode::DeviceErrorState),
                Some("设备内部异常 0x99"),
                None,
            ),
            "设备处于异常状态"
        );
        assert_eq!(
            short_error_text(None, Some("无线认证失败（NM 原因码 7）"), None),
            "无线认证失败"
        );
        assert_eq!(
            wifi_direct_error_text(
                Some(ErrorCode::WifiNoDedicatedNic),
                Some(WifiDirectHostStatus::UserWifiBusy),
            ),
            Some("无线网卡已被占用")
        );
    }
}
