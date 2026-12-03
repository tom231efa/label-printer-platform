//! HTTP endpoints for the local-agent subsystem:
//! - Agent protocol routes (independent bearer / pair-code auth, no admin cookie/CSRF middleware)
//! - Unauthenticated installer & binary distribution routes (`LP_AGENT_DIST_DIR`)
//! - Admin management routes (mounted under authenticated `/api`)

use crate::{
    AppState,
    agent::{
        auto_printer_name, catalog, channel_links, channels, dist_content_type,
        hub::EnrollSource,
        is_agent_model_for_transport, resolve_dist_file,
        store::{self as agent_store, TokenCheck},
        transport, ws,
    },
    error::{ApiResult, AppError},
    model::PrinterInput,
    models,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use lp_agent_proto::{
    AgentEndpoint, EnrollRequest, EnrollResponse, MessageBody, TransportKind,
    messages::AgentUninstallRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const UNINSTALL_RPC_TIMEOUT: Duration = Duration::from_secs(15);

struct EnrollClientSource(EnrollSource);

impl FromRequestParts<AppState> for EnrollClientSource {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let source = state
            .sessions
            .client_ip(&parts.extensions, &parts.headers)
            .map_or(EnrollSource::Unknown, EnrollSource::Ip);
        Ok(Self(source))
    }
}

/// Agent protocol routes nested under `/api` WITHOUT admin cookie/CSRF middleware.
pub fn agent_api_routes() -> Router<AppState> {
    let enroll = Router::new()
        .route("/agents/enroll", post(enroll_agent))
        .layer(DefaultBodyLimit::max(8 * 1024));
    Router::new()
        .merge(enroll)
        .route("/agent/ws", get(ws::ws_handler))
        .route("/agent/catalog", get(get_catalog))
        .route("/agent/jobs/{job_id}/payload", get(download_job_payload))
}

/// Unauthenticated installer script and binary download routes mounted at root.
pub fn dist_routes() -> Router<AppState> {
    Router::new()
        .route("/agent/install.sh", get(download_install_sh))
        .route("/agent/install.ps1", get(download_install_ps1))
        .route("/agent/download/{file}", get(download_dist_file))
}

/// Admin routes mounted under the authenticated `/api` router.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/agents", get(list_agents))
        .route("/agents/pair-codes", post(create_pair_code))
        .route("/agents/{id}", patch(rename_agent))
        .route("/agents/{id}/devices/register", post(register_agent_device))
        .route(
            "/agents/{id}/devices/switch-editor-lite",
            post(retry_switch_editor_lite),
        )
        .route("/agents/{id}/uninstall", post(uninstall_agent))
        .merge(crate::agent::wifi_api::routes())
}

async fn enroll_agent(
    State(s): State<AppState>,
    source: EnrollClientSource,
    Json(input): Json<EnrollRequest>,
) -> Response {
    if let Some(retry_after) = s.agents.check_enroll_rate_limit(&source.0) {
        let retry_val = HeaderValue::from_str(&retry_after.to_string())
            .unwrap_or_else(|_| HeaderValue::from_static("60"));
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_val)],
            Json(json!({"error": "登记过于频繁，请稍后重试"})),
        )
            .into_response();
    }
    match agent_store::enroll_with_pair_code(&s.store, &input) {
        Ok(enrolled) => {
            let body = EnrollResponse {
                agent_id: enrolled.record.agent_id,
                agent_token: enrolled.agent_token,
                ws_path: Some("/api/agent/ws".into()),
                catalog_hash: Some(catalog::current_catalog().catalog_hash.clone()),
            };
            (StatusCode::OK, Json(body)).into_response()
        }
        Err(err) => {
            s.agents.record_enroll_failure(source.0);
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": err.to_string()})),
            )
                .into_response()
        }
    }
}

fn require_active_agent_token(s: &AppState, headers: &HeaderMap) -> Result<String, Box<Response>> {
    let Some(token) = ws::extract_bearer(headers) else {
        return Err(Box::new(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "缺少代理令牌"})),
            )
                .into_response(),
        ));
    };
    match agent_store::verify_agent_token(&s.store, token) {
        Ok(TokenCheck::Active(rec)) => Ok(rec.agent_id),
        Ok(TokenCheck::Removed { .. }) => Err(Box::new(
            (
                StatusCode::FORBIDDEN,
                Json(json!({"error": "代理已删除", "code": "agent_removed"})),
            )
                .into_response(),
        )),
        Ok(TokenCheck::Unknown) => Err(Box::new(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "代理令牌无效"})),
            )
                .into_response(),
        )),
        Err(_) => Err(Box::new(
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "令牌校验失败"})),
            )
                .into_response(),
        )),
    }
}

async fn get_catalog(State(s): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_active_agent_token(&s, &headers) {
        return *resp;
    }
    (StatusCode::OK, Json(catalog::current_catalog())).into_response()
}

async fn download_job_payload(
    State(s): State<AppState>,
    Path(job_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let agent_id = match require_active_agent_token(&s, &headers) {
        Ok(id) => id,
        Err(resp) => return *resp,
    };
    let Some(ticket) = headers
        .get("x-payload-ticket")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "缺少载荷票据"})),
        )
            .into_response();
    };
    let Some(bytes) = s.agents.consume_payload_ticket(&agent_id, &job_id, ticket) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "载荷票据无效或已失效"})),
        )
            .into_response();
    };
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        )],
        bytes.as_ref().clone(),
    )
        .into_response()
}

async fn download_install_sh(State(s): State<AppState>) -> Response {
    serve_dist_file(&s, "install.sh").await
}

async fn download_install_ps1(State(s): State<AppState>) -> Response {
    serve_dist_file(&s, "install.ps1").await
}

async fn download_dist_file(State(s): State<AppState>, Path(file): Path<String>) -> Response {
    serve_dist_file(&s, &file).await
}

async fn serve_dist_file(s: &AppState, requested: &str) -> Response {
    let dist_dir = s.agents.dist_dir();
    let Some((path, allowed_name)) = resolve_dist_file(&dist_dir, requested) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "文件不存在"}))).into_response();
    };
    let Ok(Ok(bytes)) = tokio::task::spawn_blocking(move || std::fs::read(&path)).await else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "文件不存在"}))).into_response();
    };
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static(dist_content_type(allowed_name)),
        )],
        bytes,
    )
        .into_response()
}

async fn list_agents(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let agents = agent_store::list_active_agents(&s.store)?;
    let all_printers = s.store.printers()?;
    let all_manual_links = channel_links::list_all_manual_links(&s.store)?;
    let all_identities = crate::agent::reconcile::list_all_printer_identities(&s.store)?;
    let mut items = Vec::with_capacity(agents.len());
    for rec in agents {
        let prefix = format!("agent://{}/", rec.agent_id);
        let owned_printers: Vec<_> = all_printers
            .iter()
            .filter(|p| p.config.endpoint.starts_with(&prefix))
            .collect();
        let manual_bt_map = channel_links::manual_bt_map_for_agent(&s.store, &rec.agent_id)?;
        let live = s.agents.snapshot(&rec.agent_id);
        let online = live.is_some();
        let last_seen_at = live.as_ref().map(|l| l.last_seen_at).or(rec.last_seen_at);
        let connected_at = live.as_ref().map(|l| l.connected_at);
        let reported_devices = live.as_ref().map(|l| l.devices.as_slice()).unwrap_or(&[]);
        let el_errors = live.as_ref().map(|l| &l.editor_lite_errors);

        let mut pending_count = 0usize;
        let devices_json: Vec<Value> = reported_devices
            .iter()
            .map(|dev| {
                let bound_pid = s
                    .agents
                    .printer_id_for_channel(&rec.agent_id, dev.transport, &dev.device_key)
                    .or_else(|| {
                        (dev.transport == TransportKind::BtClassic)
                            .then(|| manual_bt_map.get(&dev.device_key).cloned())
                            .flatten()
                    });
                let matched = bound_pid
                    .as_deref()
                    .and_then(|pid| owned_printers.iter().find(|p| p.id == pid))
                    .or_else(|| {
                        AgentEndpoint::new(&rec.agent_id, dev.transport, &dev.device_key)
                            .ok()
                            .and_then(|ep| {
                                let ep_str = ep.to_string();
                                owned_printers.iter().find(|p| p.config.endpoint == ep_str)
                            })
                    })
                    .filter(|p| {
                        !crate::agent::reconcile::reported_device_conflicts_with_printer(
                            p,
                            all_identities.get(&p.id),
                            dev,
                        )
                    });
                if matched.is_none() {
                    pending_count += 1;
                }
                json!({
                    "device_key": dev.device_key,
                    "transport": dev.transport,
                    "online": dev.online,
                    "vid": dev.vid,
                    "pid": dev.pid,
                    "ieee1284_mfg": dev.ieee1284_mfg,
                    "ieee1284_mdl": dev.ieee1284_mdl,
                    "serial": dev.serial,
                    "adapter_id": dev.adapter_id,
                    "location_warning": dev.location_warning,
                    "manufacturer": dev.manufacturer,
                    "model": dev.model,
                    "adapter": dev.adapter,
                    "protocol_family": dev.protocol_family,
                    "editor_lite": dev.editor_lite,
                    "identification_confidence": dev.identification_confidence,
                    "wifi_direct": dev.wifi_direct,
                    "printer_id": matched.map(|p| &p.id),
                    "printer_name": matched.map(|p| &p.config.name),
                    "editor_lite_error": (dev.transport == TransportKind::Usb)
                        .then(|| el_errors.and_then(|m| m.get(&dev.device_key)))
                        .flatten(),
                })
            })
            .collect();

        let printers_json: Vec<Value> = owned_printers
            .iter()
            .map(|p| {
                let manual_link = all_manual_links.get(&p.id);
                let identity = all_identities.get(&p.id);
                let chs = channels::channels_for_printer_with_link(&s, p, manual_link, identity);
                let active_transport = chs.iter().find(|c| c.active).map(|c| c.transport);
                let status = if channels::is_printer_agent_busy(&s, p, manual_link, identity) {
                    "agent_busy"
                } else {
                    p.status.as_str()
                };
                json!({
                    "id": p.id,
                    "name": p.config.name,
                    "model": p.config.model,
                    "manufacturer": p.config.manufacturer,
                    "adapter": p.config.adapter,
                    "endpoint": p.config.endpoint,
                    "status": status,
                    "agent_channels": chs,
                    "active_transport": active_transport,
                    "channel_link_manual": manual_link.is_some(),
                })
            })
            .collect();

        items.push(json!({
            "agent_id": rec.agent_id,
            "name": rec.name,
            "custom_name": rec.custom_name,
            "hostname": rec.hostname,
            "os": rec.os,
            "arch": rec.arch,
            "agent_version": rec.agent_version,
            "transports": rec.transports,
            "online": online,
            "created_at": rec.created_at,
            "connected_at": connected_at,
            "last_seen_at": last_seen_at,
            "device_count": owned_printers.len() + pending_count,
            "printer_count": owned_printers.len(),
            "online_device_count": reported_devices.iter().filter(|d| d.online).count(),
            "pending_device_count": pending_count,
            "features": live.as_ref().map(|l| l.features.as_slice()).unwrap_or(&[]),
            "wifi_direct_status": live.as_ref().and_then(|l| l.wifi_direct_status),
            "selection_configured": live.as_ref().map(|l| l.selection_configured),
            "selection_unknown": live.as_ref().map(|l| l.selection_unknown),
            "selected_devices": live.as_ref().and_then(|l| l.selected_devices.as_ref()),
            "capacity": s.agents.capacity_view(&rec.agent_id),
            "devices": devices_json,
            "printers": printers_json,
        }));
    }

    items.sort_by(|a, b| {
        let a_on = a["online"].as_bool().unwrap_or(false);
        let b_on = b["online"].as_bool().unwrap_or(false);
        b_on.cmp(&a_on).then_with(|| {
            let a_ts = a["last_seen_at"]
                .as_i64()
                .or_else(|| a["created_at"].as_i64())
                .unwrap_or(0);
            let b_ts = b["last_seen_at"]
                .as_i64()
                .or_else(|| b["created_at"].as_i64())
                .unwrap_or(0);
            b_ts.cmp(&a_ts)
        })
    });

    Ok(Json(json!({
        "items": items,
        "installers": s.agents.installers(),
    })))
}

async fn create_pair_code(State(s): State<AppState>) -> ApiResult<(StatusCode, Json<Value>)> {
    let issued = agent_store::issue_default_pair_code(&s.store)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": issued.id,
            "pair_code": issued.pair_code,
            "expires_at": issued.expires_at,
            "installers": s.agents.installers(),
        })),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameAgentInput {
    name: String,
}

async fn rename_agent(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<RenameAgentInput>,
) -> ApiResult<Json<Value>> {
    let updated = agent_store::rename_agent(&s.store, &id, &input.name)
        .map_err(|e| AppError::bad(e.to_string()))?
        .ok_or_else(AppError::missing)?;
    Ok(Json(json!({
        "agent_id": updated.agent_id,
        "name": updated.name,
        "custom_name": updated.custom_name,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterDeviceInput {
    device_key: String,
    adapter: String,
    model: String,
    #[serde(default)]
    transport: Option<TransportKind>,
    #[serde(default)]
    name: Option<String>,
}

async fn register_agent_device(
    State(s): State<AppState>,
    Path(agent_id): Path<String>,
    Json(input): Json<RegisterDeviceInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    agent_store::ensure_agent_active(&s.store, &agent_id).map_err(|_| AppError::missing())?;
    let transport = input.transport.unwrap_or(TransportKind::Usb);
    if !matches!(
        transport,
        TransportKind::Usb
            | TransportKind::BtClassic
            | TransportKind::Ble
            | TransportKind::WifiDirect
    ) {
        return Err(AppError::bad("暂不支持该代理连接方式"));
    }
    let model = models::find(&input.adapter, &input.model)
        .filter(|m| is_agent_model_for_transport(m, transport))
        .ok_or_else(|| AppError::bad("该机型不支持此代理连接方式"))?;
    let endpoint = AgentEndpoint::new(&agent_id, transport, input.device_key.trim())
        .map_err(|e| AppError::bad(format!("设备标识无效：{e}")))?;
    let Some(reported_dev) = s
        .agents
        .reported_device(&agent_id, transport, &endpoint.device_key)
    else {
        return Err(AppError::conflict("设备未上报或已离线"));
    };
    if let Some(existing) = agent_store::find_printer_by_endpoint(&s.store, &endpoint.to_string())?
    {
        let existing_id = crate::agent::reconcile::read_printer_identity(&s.store, &existing.id)?;
        if crate::agent::reconcile::reported_device_conflicts_with_printer(
            &existing,
            existing_id.as_ref(),
            &reported_dev,
        ) || existing.config.adapter != model.adapter
            || existing.config.model != model.name
        {
            return Err(AppError::conflict(
                "设备身份与已注册打印机不匹配，请先删除旧打印机",
            ));
        }
    }
    if transport == TransportKind::BtClassic
        && channel_links::find_printer_id_for_manual_bt(&s.store, &agent_id, &endpoint.device_key)?
            .is_some()
    {
        return Err(AppError::conflict("该设备已关联"));
    }

    let display_name = match input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        Some(custom) => custom.to_owned(),
        None => auto_printer_name(model.name, &endpoint.device_key),
    };
    let printer_input = PrinterInput {
        name: display_name,
        manufacturer: model.manufacturer.to_owned(),
        model: model.name.to_owned(),
        location: String::new(),
        adapter: model.adapter.to_owned(),
        endpoint: endpoint.to_string(),
        web_url: None,
        media_width_mm: transport::default_media_width(model),
        enabled: true,
    };
    s.config
        .printer(&printer_input)
        .map_err(|e| AppError::bad(e.to_string()))?;

    let (printer, created) = agent_store::auto_register_printer(&s.store, printer_input)
        .map_err(|e| AppError::conflict(e.to_string()))?;
    let _ = agent_store::record_printer_agent_serial(
        &s.store,
        &printer.id,
        channels::reported_serial(&reported_dev),
    );
    channels::bind_registered_channel(
        &s.agents,
        &agent_id,
        transport,
        &endpoint.device_key,
        &printer.id,
    );
    if s.agents.is_online(&agent_id) {
        let _ = if transport == TransportKind::WifiDirect {
            transport::probe_and_align_width_manual(&s, &printer).await
        } else {
            transport::probe_and_align_width(&s, &printer).await
        };
    }
    let latest = s.store.printer(&printer.id)?.unwrap_or(printer);
    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(channels::enrich_printer_view(
            &s,
            &latest,
            crate::supplies::with_look(&latest),
        )),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwitchEditorLiteInput {
    device_key: String,
}

async fn retry_switch_editor_lite(
    State(s): State<AppState>,
    Path(agent_id): Path<String>,
    Json(input): Json<SwitchEditorLiteInput>,
) -> ApiResult<Json<Value>> {
    agent_store::ensure_agent_active(&s.store, &agent_id).map_err(|_| AppError::missing())?;
    if !s.agents.is_online(&agent_id) {
        return Err(AppError::conflict("代理离线"));
    }
    let key = input.device_key.trim();
    if key.is_empty() {
        return Err(AppError::bad("设备标识无效"));
    }
    s.agents.clear_editor_lite_attempt(&agent_id, key);
    let new_key = transport::switch_editor_lite_manual(&s, &agent_id, key)
        .await
        .map_err(|e| AppError::conflict(e.to_string()))?;
    Ok(Json(json!({ "ok": true, "new_device_key": new_key })))
}

async fn uninstall_agent(
    State(s): State<AppState>,
    Path(agent_id): Path<String>,
) -> ApiResult<Json<Value>> {
    agent_store::ensure_agent_active(&s.store, &agent_id).map_err(|_| AppError::missing())?;
    if agent_store::agent_has_unresolved_jobs(&s.store, &agent_id)? {
        return Err(AppError::conflict("设备有未完成任务，无法卸载"));
    }

    let online = s.agents.is_online(&agent_id);
    if online {
        let reply = s
            .agents
            .send_request(
                &agent_id,
                MessageBody::AgentUninstall(AgentUninstallRequest {}),
                UNINSTALL_RPC_TIMEOUT,
            )
            .await
            .map_err(|_| AppError::conflict("代理未响应卸载请求"))?;
        match reply {
            MessageBody::AgentUninstallResult(res) => {
                if !res.accepted {
                    let msg = res
                        .error_message
                        .as_deref()
                        .map(str::trim)
                        .filter(|m| !m.is_empty())
                        .unwrap_or("代理拒绝卸载");
                    return Err(AppError::conflict(msg));
                }
            }
            MessageBody::Error(e) => {
                return Err(AppError::conflict(e.message));
            }
            _ => return Err(AppError::conflict("代理卸载响应无效")),
        }
    }

    let removed_printers = agent_store::remove_agent_and_printers(&s.store, &agent_id, online)
        .map_err(|e| AppError::conflict(e.to_string()))?
        .ok_or_else(AppError::missing)?;
    s.agents.kick_agent(&agent_id);

    Ok(Json(json!({
        "agent_id": agent_id,
        "online_uninstalled": online,
        "removed_printers": removed_printers,
    })))
}
