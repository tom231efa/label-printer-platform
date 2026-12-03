//! Platform-to-agent Epson maintenance operations: tape feed and persistent device settings.

use super::wifi;
use crate::{
    AppState,
    agent::{
        channels,
        transport::{short_error_text, wifi_host_status_for},
    },
    model::Printer,
    protocol::epson::{
        self, DeviceSettings, FeedError, FeedOutcome, ReadSettingsOutcome, SettingWriteResult,
        SettingsError, WriteSettingsOutcome, frames::DeviceSetting,
    },
};
use anyhow::Context;
use base64::{Engine, engine::general_purpose::STANDARD};
use lp_agent_proto::{
    DeviceSettingsOp, DeviceSettingsRequest, DeviceTapeFeedRequest, ErrorCode, MessageBody,
    SettingChange, TransportKind, WifiDirectHostStatus,
};
use std::time::Duration;

const FEED_RPC_TIMEOUT: Duration = Duration::from_secs(45);
const SETTINGS_RPC_TIMEOUT: Duration = Duration::from_secs(30);

/// Executes an Epson USB tape feed / feed-and-cut through a local agent.
pub async fn epson_tape_feed(
    state: &AppState,
    printer: &Printer,
    cut: bool,
) -> std::result::Result<FeedOutcome, FeedError> {
    let channel = channels::resolve_channel(state, printer).map_err(FeedError::Device)?;
    if matches!(
        channel.transport,
        TransportKind::BtClassic | TransportKind::Ble
    ) {
        return Err(FeedError::CutProhibited("蓝牙连接不支持送带".into()));
    }
    if !state.agents.is_online(&channel.agent_id) {
        return Err(FeedError::Device(anyhow::anyhow!("代理离线")));
    }
    let _slot_guard = state
        .agents
        .acquire_manual_op_slot(
            &channel.agent_id,
            Some(&printer.id),
            &channel.device_key,
            channel.transport,
            channel.adapter_id.as_deref(),
        )
        .await
        .map_err(|e| FeedError::Device(anyhow::Error::new(e)))?;
    let profile = epson::profile(&printer.config.model).map_err(FeedError::Device)?;
    let req = DeviceTapeFeedRequest {
        device_key: channel.device_key.clone(),
        transport: channel.transport,
        model: printer.config.model.clone(),
        cut,
        status_length: profile.status_length,
        use_ownership_lock: matches!(profile.status_length, 20 | 22 | 78),
        ep0_recipient: None,
    };
    let rpc_timeout = if channel.transport == TransportKind::WifiDirect {
        wifi::WIFI_DIRECT_FEED_RPC_TIMEOUT
    } else {
        FEED_RPC_TIMEOUT
    };
    let reply = state
        .agents
        .send_printer_request(&channel, MessageBody::DeviceTapeFeed(req), rpc_timeout)
        .await
        .map_err(FeedError::Device)?;
    let res = match reply {
        MessageBody::DeviceTapeFeedResult(r) => r,
        MessageBody::Error(e) => {
            return Err(FeedError::Device(anyhow::anyhow!(
                "{}",
                short_error_text(
                    Some(e.code),
                    Some(&e.message),
                    wifi_host_status_for(state, &channel.agent_id, channel.transport),
                )
            )));
        }
        _ => return Err(FeedError::Device(anyhow::anyhow!("代理响应无效"))),
    };
    if !res.ok {
        let msg = short_error_text(
            res.error_code,
            res.error_message.as_deref(),
            wifi_host_status_for(state, &channel.agent_id, channel.transport),
        );
        if res.error_code == Some(ErrorCode::UnsupportedOperation) {
            return Err(FeedError::CutProhibited(msg));
        }
        return Err(FeedError::Device(anyhow::anyhow!("{msg}")));
    }
    let raw_b64 = res
        .final_raw_status_b64
        .as_deref()
        .context("缺少设备状态数据")
        .map_err(FeedError::Device)?;
    let raw = STANDARD
        .decode(raw_b64)
        .context("设备状态编码无效")
        .map_err(FeedError::Device)?;
    let status =
        epson::parse_status_for_model(&printer.config.model, &raw).map_err(FeedError::Device)?;
    let warnings = status
        .media_constraints()
        .map(|c| c.warnings)
        .unwrap_or_default();
    Ok(FeedOutcome { status, warnings })
}

/// Reads Epson persistent device settings through a local agent.
pub async fn epson_read_settings(
    state: &AppState,
    printer: &Printer,
) -> std::result::Result<ReadSettingsOutcome, SettingsError> {
    let channel = channels::resolve_channel(state, printer).map_err(SettingsError::Device)?;
    if matches!(
        channel.transport,
        TransportKind::BtClassic | TransportKind::Ble
    ) {
        return Err(SettingsError::Unsupported("蓝牙连接不支持设备设置".into()));
    }
    if !state.agents.is_online(&channel.agent_id) {
        return Err(SettingsError::Device(anyhow::anyhow!("代理离线")));
    }
    let _slot_guard = state
        .agents
        .acquire_manual_op_slot(
            &channel.agent_id,
            Some(&printer.id),
            &channel.device_key,
            channel.transport,
            channel.adapter_id.as_deref(),
        )
        .await
        .map_err(|e| SettingsError::Device(anyhow::Error::new(e)))?;
    let profile = epson::profile(&printer.config.model).map_err(SettingsError::Device)?;
    let mut items = Vec::new();
    if profile.device_setting_half_cut_depth {
        items.push(DeviceSetting::HalfCutDepth.item_id());
    }
    if profile.device_setting_power_off {
        items.push(DeviceSetting::PowerOffTimer.item_id());
    }
    if items.is_empty() {
        return Err(SettingsError::Unsupported("该机型不支持设备设置".into()));
    }
    let req = DeviceSettingsRequest {
        device_key: channel.device_key.clone(),
        transport: channel.transport,
        model: printer.config.model.clone(),
        status_length: profile.status_length,
        use_ownership_lock: matches!(profile.status_length, 20 | 22 | 78),
        ep0_recipient: None,
        op: DeviceSettingsOp::Read { items },
    };
    let rpc_timeout = if channel.transport == TransportKind::WifiDirect {
        wifi::WIFI_DIRECT_SETTINGS_RPC_TIMEOUT
    } else {
        SETTINGS_RPC_TIMEOUT
    };
    let reply = state
        .agents
        .send_printer_request(&channel, MessageBody::DeviceSettings(req), rpc_timeout)
        .await
        .map_err(SettingsError::Device)?;
    let res = match reply {
        MessageBody::DeviceSettingsResult(r) => r,
        MessageBody::Error(e) => {
            return Err(SettingsError::Device(anyhow::anyhow!(
                "{}",
                short_error_text(
                    Some(e.code),
                    Some(&e.message),
                    wifi_host_status_for(state, &channel.agent_id, channel.transport),
                )
            )));
        }
        _ => return Err(SettingsError::Device(anyhow::anyhow!("代理响应无效"))),
    };
    if !res.ok {
        return Err(map_settings_error(
            res.error_code,
            res.error_message.as_deref(),
            wifi_host_status_for(state, &channel.agent_id, channel.transport),
        ));
    }
    let mut settings = DeviceSettings {
        half_cut_depth: None,
        power_off: None,
    };
    for v in res.values {
        if v.item_id == DeviceSetting::HalfCutDepth.item_id() {
            settings.half_cut_depth = Some(v.value);
        } else if v.item_id == DeviceSetting::PowerOffTimer.item_id() {
            settings.power_off = Some(v.value);
        }
    }
    let status =
        decode_settings_status(&printer.config.model, res.final_raw_status_b64.as_deref())?;
    Ok(ReadSettingsOutcome { settings, status })
}

/// Writes Epson persistent device settings through a local agent.
pub async fn epson_write_settings(
    state: &AppState,
    printer: &Printer,
    changes: &[(DeviceSetting, u8)],
) -> std::result::Result<WriteSettingsOutcome, SettingsError> {
    let channel = channels::resolve_channel(state, printer).map_err(SettingsError::Device)?;
    if matches!(
        channel.transport,
        TransportKind::BtClassic | TransportKind::Ble
    ) {
        return Err(SettingsError::Unsupported("蓝牙连接不支持设备设置".into()));
    }
    if !state.agents.is_online(&channel.agent_id) {
        return Err(SettingsError::Device(anyhow::anyhow!("代理离线")));
    }
    let _slot_guard = state
        .agents
        .acquire_manual_op_slot(
            &channel.agent_id,
            Some(&printer.id),
            &channel.device_key,
            channel.transport,
            channel.adapter_id.as_deref(),
        )
        .await
        .map_err(|e| SettingsError::Device(anyhow::Error::new(e)))?;
    let profile = epson::profile(&printer.config.model).map_err(SettingsError::Device)?;
    let wire_changes: Vec<SettingChange> = changes
        .iter()
        .map(|&(setting, value)| SettingChange {
            item_id: setting.item_id(),
            value,
        })
        .collect();
    let req = DeviceSettingsRequest {
        device_key: channel.device_key.clone(),
        transport: channel.transport,
        model: printer.config.model.clone(),
        status_length: profile.status_length,
        use_ownership_lock: matches!(profile.status_length, 20 | 22 | 78),
        ep0_recipient: None,
        op: DeviceSettingsOp::Write {
            changes: wire_changes,
        },
    };
    let rpc_timeout = if channel.transport == TransportKind::WifiDirect {
        wifi::WIFI_DIRECT_SETTINGS_RPC_TIMEOUT
    } else {
        SETTINGS_RPC_TIMEOUT
    };
    let reply = state
        .agents
        .send_printer_request(&channel, MessageBody::DeviceSettings(req), rpc_timeout)
        .await
        .map_err(SettingsError::Device)?;
    let res = match reply {
        MessageBody::DeviceSettingsResult(r) => r,
        MessageBody::Error(e) => {
            return Err(SettingsError::Device(anyhow::anyhow!(
                "{}",
                short_error_text(
                    Some(e.code),
                    Some(&e.message),
                    wifi_host_status_for(state, &channel.agent_id, channel.transport),
                )
            )));
        }
        _ => return Err(SettingsError::Device(anyhow::anyhow!("代理响应无效"))),
    };

    let completed: Vec<SettingWriteResult> = res
        .writes
        .iter()
        .filter_map(|w| {
            let setting = setting_from_item_id(w.item_id)?;
            Some(SettingWriteResult {
                setting,
                previous: w.previous,
                requested: w.requested,
                value: w.value,
            })
        })
        .collect();

    if !res.ok {
        let wifi_host_status = wifi_host_status_for(state, &channel.agent_id, channel.transport);
        let msg = short_error_text(
            res.error_code,
            res.error_message.as_deref(),
            wifi_host_status,
        );
        if !completed.is_empty()
            && let Some(&(failed, requested)) = changes.get(completed.len())
        {
            return Err(SettingsError::WriteFailed {
                completed,
                failed,
                previous: None,
                requested,
                error: anyhow::anyhow!("{msg}"),
            });
        }
        return Err(map_settings_error(
            res.error_code,
            res.error_message.as_deref(),
            wifi_host_status,
        ));
    }
    let status =
        decode_settings_status(&printer.config.model, res.final_raw_status_b64.as_deref())?;
    Ok(WriteSettingsOutcome {
        results: completed,
        status,
    })
}

fn setting_from_item_id(item_id: u16) -> Option<DeviceSetting> {
    if item_id == DeviceSetting::HalfCutDepth.item_id() {
        Some(DeviceSetting::HalfCutDepth)
    } else if item_id == DeviceSetting::PowerOffTimer.item_id() {
        Some(DeviceSetting::PowerOffTimer)
    } else {
        None
    }
}

fn map_settings_error(
    code: Option<ErrorCode>,
    msg: Option<&str>,
    wifi_host_status: Option<WifiDirectHostStatus>,
) -> SettingsError {
    let text = short_error_text(code, msg, wifi_host_status);
    match code {
        Some(ErrorCode::UnsupportedOperation) => SettingsError::Unsupported(text),
        Some(ErrorCode::InvalidRequest) => SettingsError::InvalidValue(text),
        _ => SettingsError::Device(anyhow::anyhow!("{text}")),
    }
}

fn decode_settings_status(
    model: &str,
    raw_b64: Option<&str>,
) -> std::result::Result<epson::EpsonStatus, SettingsError> {
    let b64 = raw_b64
        .context("缺少设备状态数据")
        .map_err(SettingsError::Device)?;
    let raw = STANDARD
        .decode(b64)
        .context("设备状态编码无效")
        .map_err(SettingsError::Device)?;
    epson::parse_status_for_model(model, &raw).map_err(SettingsError::Device)
}
