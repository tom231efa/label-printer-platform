//! Direct device maintenance operations (tape feed and Epson persistent device settings).
//!
//! Routes are mounted under the authenticated `/api` router (Bearer token or session + CSRF).
//! Every operation shares the per-endpoint `AppState::device_lock`, verifies the printer's
//! `target_fingerprint` after acquiring the lock, and rejects printers with a `sending` print job.
use crate::{
    AppState,
    error::{ApiResult, AppError},
    model::Printer,
    models::{self, Epson, Model, Proof},
    protocol::epson::{
        self, DeviceSettings, FeedError, SettingWriteResult, SettingsError, frames::DeviceSetting,
    },
    worker,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::Future;
use tokio::sync::OwnedMutexGuard;

#[path = "device_ops_cache.rs"]
mod cache;
pub use cache::{CachedDeviceSettings, DeviceSettingsCache};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/printers/{id}/tape-feed", post(tape_feed))
        .route("/printers/{id}/cancel", post(cancel_printer_job))
        .route(
            "/printers/{id}/device-settings",
            get(get_device_settings).put(put_device_settings),
        )
        .route(
            "/printers/{id}/device-settings/read",
            post(read_device_settings),
        )
        .route(
            "/printers/{id}/half-cut-test",
            post(crate::epson_half_cut_test::half_cut_test),
        )
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TapeFeedInput {
    cut: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DeviceSettingsInput {
    half_cut_depth: Option<u8>,
    power_off: Option<u8>,
    confirm_unverified_model: bool,
}

/// Runs a device operation to completion even when the HTTP client goes away.
///
/// Axum drops a handler's future when the connection closes. A dropped session would never send
/// the ownership release (UDP 3) and the printer would stay reserved, so the whole operation,
/// including its endpoint lock and audit record, runs as its own task.
async fn detached<T, F>(work: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: Future<Output = ApiResult<T>> + Send + 'static,
{
    tokio::spawn(work).await.map_err(|error| {
        eprintln!("detached device op failed: {error:#}");
        AppError::conflict("设备操作异常")
    })?
}

async fn acquire_op_lock(
    state: &AppState,
    printer: &Printer,
    op_label: &str,
    fail_audit: Option<(&str, &str)>,
) -> ApiResult<(OwnedMutexGuard<()>, Printer)> {
    let gate = state.device_lock(&printer.config.endpoint).await;
    let Ok(hold) = gate.try_lock_owned() else {
        let message = "设备忙碌，请稍后重试";
        if let Some((action, detail_prefix)) = fail_audit {
            let _ = state.store.record_audit(
                action,
                &printer.id,
                &format!("{}：{detail_prefix}已拒绝：{message}", printer.config.name),
            );
        }
        return Err(AppError::conflict(message));
    };
    let current = state
        .store
        .printer(&printer.id)?
        .ok_or_else(AppError::missing)?;
    if current.config.target_fingerprint() != printer.config.target_fingerprint() {
        return Err(AppError::conflict("设备配置已变化，请刷新重试"));
    }
    if state
        .store
        .host_has_sending_jobs(&current.config.endpoint)?
    {
        let _ = op_label;
        let message = "设备正在打印，请稍后重试";
        if let Some((action, detail_prefix)) = fail_audit {
            let _ = state.store.record_audit(
                action,
                &current.id,
                &format!("{}：{detail_prefix}已拒绝：{message}", current.config.name),
            );
        }
        return Err(AppError::conflict(message));
    }
    Ok((hold, current))
}

async fn is_device_busy(state: &AppState, printer: &Printer) -> ApiResult<bool> {
    if state
        .store
        .host_has_sending_jobs(&printer.config.endpoint)?
    {
        return Ok(true);
    }
    let gate = state.device_lock(&printer.config.endpoint).await;
    Ok(gate.try_lock().is_err())
}

fn printer_view(state: &AppState, printer: &Printer) -> ApiResult<Value> {
    let mut value = crate::supplies::with_look(printer);
    value["polling"] =
        serde_json::to_value(state.polling.snapshot_for(printer)).map_err(anyhow::Error::from)?;
    Ok(crate::agent::channels::enrich_printer_view(
        state, printer, value,
    ))
}

fn record_epson_observation(
    state: &AppState,
    current: &Printer,
    status: epson::EpsonStatus,
) -> ApiResult<Value> {
    if let Ok((status_name, cap)) = worker::epson_observation(&current.config, status) {
        let _ = state
            .store
            .record_poll_observation(current, &status_name, Some(cap), None);
        state.polling.record_activity(
            &current.config.endpoint,
            &crate::polling::observation_key(current),
            true,
        );
    }
    let updated = state
        .store
        .printer(&current.id)?
        .ok_or_else(AppError::missing)?;
    printer_view(state, &updated)
}

fn require_epson_settings_model(
    state: &AppState,
    printer: &Printer,
) -> ApiResult<(&'static Model, &'static Epson)> {
    if printer.config.adapter != "epson_labelworks" {
        return Err(AppError::bad("该机型不支持此功能"));
    }
    state
        .config
        .printer(&printer.config)
        .map_err(|e| AppError::bad_err("device settings config invalid", e))?;
    let entry = models::find(&printer.config.adapter, &printer.config.model)
        .ok_or_else(|| AppError::bad("该机型不支持设备设置"))?;
    let profile = entry
        .epson()
        .ok_or_else(|| AppError::bad("该机型不支持设备设置"))?;
    if !profile.supports_device_settings() {
        return Err(AppError::bad("该机型不支持设备设置"));
    }
    Ok((entry, profile))
}

fn setting_supported(profile: &Epson, setting: DeviceSetting) -> bool {
    match setting {
        DeviceSetting::HalfCutDepth => profile.device_setting_half_cut_depth,
        DeviceSetting::PowerOffTimer => profile.device_setting_power_off,
    }
}

fn power_off_text(value: u8) -> &'static str {
    match value {
        0 => "关闭",
        1 => "5 分钟",
        2 => "15 分钟",
        3 => "60 分钟",
        _ => "未知",
    }
}

fn format_setting_value(setting: DeviceSetting, value: u8) -> String {
    match setting {
        DeviceSetting::HalfCutDepth => format!("档位 {}", value + 1),
        DeviceSetting::PowerOffTimer => power_off_text(value).to_owned(),
    }
}

fn format_requested_summary(changes: &[(DeviceSetting, u8)]) -> String {
    changes
        .iter()
        .map(|&(setting, value)| {
            format!(
                "{} → {}",
                setting.label(),
                format_setting_value(setting, value)
            )
        })
        .collect::<Vec<_>>()
        .join("；")
}

fn format_written_summary(results: &[SettingWriteResult]) -> String {
    results
        .iter()
        .map(|item| {
            let previous = item
                .previous
                .map(|v| format_setting_value(item.setting, v))
                .unwrap_or_else(|| "未知".to_owned());
            if item.value == item.requested {
                format!(
                    "{} {previous} → {}",
                    item.setting.label(),
                    format_setting_value(item.setting, item.value)
                )
            } else {
                format!(
                    "{} {previous} → {}（实际 {}）",
                    item.setting.label(),
                    format_setting_value(item.setting, item.requested),
                    format_setting_value(item.setting, item.value)
                )
            }
        })
        .collect::<Vec<_>>()
        .join("；")
}

async fn tape_feed(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<TapeFeedInput>,
) -> ApiResult<Json<Value>> {
    detached(run_tape_feed(s, id, input)).await
}

async fn cancel_printer_job(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    detached(run_cancel_printer_job(s, id)).await
}

async fn run_cancel_printer_job(s: AppState, id: String) -> ApiResult<Json<Value>> {
    let p = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    if p.config.adapter != models::ADAPTER_BROTHER_QL2 {
        return Err(AppError::bad("该机型不支持设备取消指令"));
    }
    s.config
        .printer(&p.config)
        .map_err(|e| AppError::bad_err("device op config invalid", e))?;
    let (hold, current) = acquire_op_lock(
        &s,
        &p,
        "取消打印",
        Some(("printer.cancel_job_failed", "取消打印")),
    )
    .await?;
    let cancel_result = if current.config.endpoint.starts_with("agent://") {
        crate::agent::brother_ql2::cancel_printer_job(&s, &current).await
    } else {
        crate::protocol::brother_ql2::cancel_job(&current.config.endpoint).await
    };
    drop(hold);
    match cancel_result {
        Ok(()) => {
            s.store.record_audit(
                "printer.cancel_job",
                &current.id,
                &format!("{}：已发送取消打印指令", current.config.name),
            )?;
            let _ = worker::probe(&s, &current).await;
            let updated = s
                .store
                .printer(&current.id)?
                .ok_or_else(AppError::missing)?;
            Ok(Json(json!({
                "canceled": true,
                "printer": printer_view(&s, &updated)?,
            })))
        }
        Err(error) => {
            let message = crate::error::log_user_message(
                &format!("cancel printer job failed ({})", current.id),
                &error,
            );
            let _ = s.store.record_audit(
                "printer.cancel_job_failed",
                &current.id,
                &format!("{}：取消打印失败：{message}", current.config.name),
            );
            Err(AppError::conflict(message))
        }
    }
}

async fn run_tape_feed(s: AppState, id: String, input: TapeFeedInput) -> ApiResult<Json<Value>> {
    let p = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    if p.config.adapter != "epson_labelworks" {
        return Err(AppError::bad("仅 Epson 机型支持传送标签带"));
    }
    s.config
        .printer(&p.config)
        .map_err(|e| AppError::bad_err("device op config invalid", e))?;
    let label = if input.cut {
        "传送裁切标签带"
    } else {
        "传送标签带"
    };
    let (_hold, current) =
        acquire_op_lock(&s, &p, "进带", Some(("printer.tape_feed_failed", label))).await?;
    let feed_result = if current.config.endpoint.starts_with("agent://") {
        crate::agent::transport::epson_tape_feed(&s, &current, input.cut).await
    } else {
        epson::tape_feed(&current.config.endpoint, &current.config.model, input.cut).await
    };
    match feed_result {
        Ok(outcome) => {
            let value = record_epson_observation(&s, &current, outcome.status)?;
            let action = if input.cut {
                "printer.tape_feed_cut"
            } else {
                "printer.tape_feed"
            };
            s.store.record_audit(
                action,
                &current.id,
                &format!("{}：{label}完成", current.config.name),
            )?;
            Ok(Json(json!({
                "cut": input.cut,
                "warnings": outcome.warnings,
                "printer": value,
            })))
        }
        Err(FeedError::CutProhibited(reason)) => {
            let _ = s.store.record_audit(
                "printer.tape_feed_failed",
                &current.id,
                &format!("{}：{label}已拒绝：{reason}", current.config.name),
            );
            Err(AppError::bad(reason))
        }
        Err(FeedError::Device(error)) => {
            let message = crate::error::log_user_message(
                &format!("tape feed failed ({})", current.id),
                &error,
            );
            let _ = s.store.record_audit(
                "printer.tape_feed_failed",
                &current.id,
                &format!("{}：{label}失败：{message}", current.config.name),
            );
            Err(AppError::conflict(message))
        }
    }
}

/// Pure read-only cache lookup. Never initiates a device session, waits on locks, or mutates state.
async fn get_device_settings(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let p = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    let (entry, profile) = require_epson_settings_model(&s, &p)?;
    let cached = s.device_settings.get(&p.id, &p.config.target_fingerprint());
    let busy = is_device_busy(&s, &p).await?;
    let printer_value = printer_view(&s, &p)?;
    Ok(Json(json!({
        "printer_id": p.id,
        "model": p.config.model,
        "proof": entry.proof,
        "supported": {
            "half_cut_depth": profile.device_setting_half_cut_depth,
            "power_off": profile.device_setting_power_off,
        },
        "settings": cached.map(|item| item.settings),
        "cached": true,
        "observed_at": cached.map(|item| item.observed_at),
        "busy": busy,
        "printer": printer_value,
    })))
}

/// Explicit CSRF-protected live read. Returns cached settings without opening a session when the
/// device is busy/printing and a prior reading exists, or 409 when busy with no cached reading.
async fn read_device_settings(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    detached(run_read_settings(s, id)).await
}

async fn run_read_settings(s: AppState, id: String) -> ApiResult<Json<Value>> {
    let p = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    let (entry, profile) = require_epson_settings_model(&s, &p)?;
    let (_hold, current) = match acquire_op_lock(&s, &p, "读取设备设置", None).await {
        Ok(acquired) => acquired,
        Err(busy_err) => {
            if let Some(cached) = s.device_settings.get(&p.id, &p.config.target_fingerprint()) {
                let printer_value = printer_view(&s, &p)?;
                return Ok(Json(json!({
                    "printer_id": p.id,
                    "model": p.config.model,
                    "proof": entry.proof,
                    "supported": {
                        "half_cut_depth": profile.device_setting_half_cut_depth,
                        "power_off": profile.device_setting_power_off,
                    },
                    "settings": cached.settings,
                    "cached": true,
                    "observed_at": cached.observed_at,
                    "busy": true,
                    "printer": printer_value,
                })));
            }
            return Err(busy_err);
        }
    };
    let read_result = if current.config.endpoint.starts_with("agent://") {
        crate::agent::transport::epson_read_settings(&s, &current).await
    } else {
        epson::read_settings(&current.config.endpoint, &current.config.model).await
    };
    match read_result {
        Ok(outcome) => {
            let observed_at = s.device_settings.store(
                &current.id,
                &current.config.target_fingerprint(),
                outcome.settings,
            );
            let printer_value = record_epson_observation(&s, &current, outcome.status)?;
            Ok(Json(json!({
                "printer_id": current.id,
                "model": current.config.model,
                "proof": entry.proof,
                "supported": {
                    "half_cut_depth": profile.device_setting_half_cut_depth,
                    "power_off": profile.device_setting_power_off,
                },
                "settings": outcome.settings,
                "cached": false,
                "observed_at": observed_at,
                "busy": false,
                "printer": printer_value,
            })))
        }
        Err(SettingsError::Unsupported(reason) | SettingsError::InvalidValue(reason)) => {
            Err(AppError::bad(reason))
        }
        Err(SettingsError::Device(error)) => Err(AppError::conflict_err(
            &format!("read device settings failed ({})", current.id),
            error,
        )),
        Err(error) => Err(AppError::conflict_err(
            &format!("read device settings failed ({})", current.id),
            anyhow::Error::from(error),
        )),
    }
}

async fn put_device_settings(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<DeviceSettingsInput>,
) -> ApiResult<Json<Value>> {
    detached(run_write_settings(s, id, input)).await
}

async fn run_write_settings(
    s: AppState,
    id: String,
    input: DeviceSettingsInput,
) -> ApiResult<Json<Value>> {
    let p = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    let (entry, profile) = require_epson_settings_model(&s, &p)?;
    let mut changes = Vec::new();
    if let Some(value) = input.half_cut_depth {
        changes.push((DeviceSetting::HalfCutDepth, value));
    }
    if let Some(value) = input.power_off {
        changes.push((DeviceSetting::PowerOffTimer, value));
    }
    if changes.is_empty() {
        return Err(AppError::bad("请至少选择一项设备设置"));
    }
    for &(setting, value) in &changes {
        if !setting_supported(profile, setting) {
            return Err(AppError::bad(format!("该机型不支持{}", setting.label())));
        }
        if value > setting.max_value() {
            return Err(AppError::bad(format!(
                "{}须在 0 到 {} 之间",
                setting.label(),
                setting.max_value()
            )));
        }
    }
    if entry.proof != Proof::Device && !input.confirm_unverified_model {
        return Err(AppError::bad("请确认后再写入该机型设备设置"));
    }
    let requested_summary = format_requested_summary(&changes);
    let audit_prefix = format!("写入设备设置（{requested_summary}）");
    let (_hold, current) = acquire_op_lock(
        &s,
        &p,
        "写入设备设置",
        Some(("printer.device_settings_write_failed", &audit_prefix)),
    )
    .await?;

    let write_result = if current.config.endpoint.starts_with("agent://") {
        crate::agent::transport::epson_write_settings(&s, &current, &changes).await
    } else {
        epson::write_settings(&current.config.endpoint, &current.config.model, &changes).await
    };
    match write_result {
        Ok(outcome) => {
            s.device_settings.merge_written(
                &current.id,
                &current.config.target_fingerprint(),
                &outcome.results,
            );
            let printer_value = record_epson_observation(&s, &current, outcome.status)?;
            let summary = format_written_summary(&outcome.results);
            s.store.record_audit(
                "printer.device_settings_write",
                &current.id,
                &format!("{}：写入设备设置完成：{summary}", current.config.name),
            )?;
            let mut settings = DeviceSettings {
                half_cut_depth: None,
                power_off: None,
            };
            let mut updated = Vec::with_capacity(outcome.results.len());
            for item in &outcome.results {
                match item.setting {
                    DeviceSetting::HalfCutDepth => settings.half_cut_depth = Some(item.value),
                    DeviceSetting::PowerOffTimer => settings.power_off = Some(item.value),
                }
                updated.push(json!({
                    "item": item.setting.key(),
                    "item_id": format!("0x{:04X}", item.setting.item_id()),
                    "previous": item.previous,
                    "requested": item.requested,
                    "value": item.value,
                }));
            }
            Ok(Json(json!({
                "printer_id": current.id,
                "model": current.config.model,
                "proof": entry.proof,
                "supported": {
                    "half_cut_depth": profile.device_setting_half_cut_depth,
                    "power_off": profile.device_setting_power_off,
                },
                "settings": settings,
                "updated": updated,
                "printer": printer_value,
            })))
        }
        Err(SettingsError::Unsupported(reason) | SettingsError::InvalidValue(reason)) => {
            let _ = s.store.record_audit(
                "printer.device_settings_write_failed",
                &current.id,
                &format!("{}：{audit_prefix}已拒绝：{reason}", current.config.name),
            );
            Err(AppError::bad(reason))
        }
        Err(SettingsError::WriteFailed {
            completed,
            failed,
            previous,
            requested,
            error,
        }) => {
            if !completed.is_empty() {
                s.device_settings.merge_written(
                    &current.id,
                    &current.config.target_fingerprint(),
                    &completed,
                );
                let done_summary = format_written_summary(&completed);
                let _ = s.store.record_audit(
                    "printer.device_settings_write",
                    &current.id,
                    &format!(
                        "{}：部分设备设置已写入：{done_summary}",
                        current.config.name
                    ),
                );
            }
            let prev_str = previous
                .map(|v| format_setting_value(failed, v))
                .unwrap_or_else(|| "未知".to_owned());
            let item_desc = format!(
                "{} {prev_str} → {}",
                failed.label(),
                format_setting_value(failed, requested)
            );
            let short_err = crate::error::log_user_message(
                &format!("write device settings failed ({}, {item_desc})", current.id),
                &error,
            );
            let _ = s.store.record_audit(
                "printer.device_settings_write_failed",
                &current.id,
                &format!(
                    "{}：写入设备设置失败（{item_desc}）：{short_err}",
                    current.config.name
                ),
            );
            let message = if completed.is_empty() {
                short_err
            } else {
                let done: Vec<String> = completed
                    .iter()
                    .map(|item| format!("{}={}", item.setting.label(), item.value))
                    .collect();
                format!(
                    "已写入 {}，写入 {} 失败：{short_err}，请刷新确认",
                    done.join("、"),
                    failed.label()
                )
            };
            Err(AppError::conflict(message))
        }
        Err(SettingsError::Device(error)) => {
            let message = crate::error::log_user_message(
                &format!("write device settings failed ({})", current.id),
                &error,
            );
            let _ = s.store.record_audit(
                "printer.device_settings_write_failed",
                &current.id,
                &format!("{}：{audit_prefix}失败：{message}", current.config.name),
            );
            Err(AppError::conflict(message))
        }
    }
}
