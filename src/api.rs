use crate::{
    AppState,
    error::{ApiResult, AppError},
    model::{CreateJob, Job, MAX_PAYLOAD, Printer, PrinterInput, digest_hex, now},
    store::{AuditQuery, JobsQuery},
    worker,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};

pub async fn serve(listener: tokio::net::TcpListener, state: AppState) -> std::io::Result<()> {
    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
}

/// Body limit for color/bicolor preview, native job, and PDF export routes (covers 40 MiB
/// base64-encoded PNG payloads plus JSON envelope, per D4). All other `/api/*` routes keep 30 MiB.
const COLOR_HEAVY_BODY_LIMIT: usize = 56 * 1024 * 1024;

pub fn router(state: AppState) -> Router {
    let heavy = Router::new()
        .route("/jobs", get(jobs).post(create_job))
        .merge(crate::editor_api::heavy_routes())
        .merge(crate::editor_assets::heavy_routes())
        .merge(crate::editor_fonts::heavy_routes())
        .merge(crate::drafts::heavy_routes())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::editor_api::limit_heavy_upload,
        ));
    let color_heavy = Router::new()
        .merge(crate::native_api::heavy_routes())
        .merge(crate::editor_api::color_heavy_routes())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::editor_api::limit_heavy_upload,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::auth::authenticate,
        ))
        .layer(DefaultBodyLimit::max(COLOR_HEAVY_BODY_LIMIT));
    let api = Router::new()
        .route("/overview", get(overview))
        .route("/settings", get(settings).put(update_settings))
        .route("/printers", get(printers).post(create_printer))
        .route("/printers/{id}", put(update_printer).delete(delete_printer))
        .route("/printers/{id}/probe", post(probe))
        .route("/printers/{id}/roll-kind", put(update_printer_roll_kind))
        .route("/jobs/{id}/cancel", post(cancel))
        .route("/jobs/{id}/resolve", post(resolve))
        .route("/audit", get(audits))
        .merge(heavy)
        .merge(crate::device_ops::routes())
        .merge(crate::editor_api::routes())
        .merge(crate::editor_assets::routes())
        .merge(crate::editor_fonts::routes())
        .merge(crate::drafts::routes())
        .merge(crate::native_api::routes())
        .merge(crate::job_recovery::routes())
        .merge(crate::print_configuration::routes())
        .merge(crate::queue_api::routes())
        .merge(crate::design_match::routes())
        .merge(crate::discovery::routes())
        .merge(crate::supplies::routes())
        .merge(crate::agent::api::admin_routes())
        .merge(crate::agent::channel_links::routes())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::auth::authenticate,
        ))
        .layer(DefaultBodyLimit::max(30 * 1024 * 1024));
    let api_root = Router::new()
        .merge(api)
        .merge(color_heavy)
        .merge(crate::agent::api::agent_api_routes());
    Router::new()
        .nest("/api", api_root)
        .merge(crate::agent::api::dist_routes())
        .merge(crate::auth::routes())
        .merge(crate::licenses::routes())
        .route("/healthz", get(|| async { Json(json!({"status":"ok"})) }))
        .route("/", get(crate::web_assets::index))
        .route(
            "/assets/{version}/color-editor/{*subpath}",
            get(crate::web_assets::versioned_color_editor_file),
        )
        .route(
            "/assets/{version}/{asset_name}",
            get(crate::web_assets::versioned_file),
        )
        .route("/{asset_name}", get(crate::web_assets::file))
        .fallback(|| async { (StatusCode::NOT_FOUND, Json(json!({"error":"路径不存在"}))) })
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    // The embedded client sets its own revalidation policy; everything else is never stored.
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert("content-security-policy", HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; base-uri 'none'; object-src 'none'; frame-ancestors 'none'; form-action 'self'"));
    response
}

/// Serializes a polled read response once, attaches a weak content ETag, and returns 304 when
/// unchanged. `security_headers` still applies `Cache-Control: no-store` so browser HTTP caches
/// never persist authenticated data to disk.
pub(crate) fn json_etag<T: serde::Serialize>(
    request: &HeaderMap,
    value: &T,
) -> ApiResult<Response> {
    let bytes = serde_json::to_vec(value).map_err(anyhow::Error::from)?;
    let digest = digest_hex(&bytes);
    let etag =
        HeaderValue::from_str(&format!("W/\"{}\"", &digest[..16])).map_err(anyhow::Error::from)?;
    if crate::web_assets::unchanged(request, &etag) {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response());
    }
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (header::ETAG, etag),
        ],
        bytes,
    )
        .into_response())
}

async fn overview(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    let snapshot = s.store.overview_snapshot()?;
    let manual_links = crate::agent::channel_links::list_all_manual_links(&s.store)?;
    let identities = crate::agent::reconcile::list_all_printer_identities(&s.store)?;
    let at = now();
    let printers: Vec<Value> = snapshot
        .printers
        .iter()
        .map(|p| {
            let view = crate::supplies::with_pool_status(p, snapshot.loads.get(&p.id), at);
            crate::agent::channels::enrich_printer_view_with_context(
                &s,
                p,
                view,
                &snapshot.printers,
                &manual_links,
                &identities,
            )
        })
        .collect();
    json_etag(
        &headers,
        &json!({
            "version": env!("CARGO_PKG_VERSION"),
            "printers": printers,
            "jobs": snapshot.recent_jobs,
            "counts": snapshot.counts,
            "settings": {"scheduling_strategy": snapshot.scheduling_strategy},
            "capabilities": {"usb_agent": true, "bt_classic_agent": true, "ble_agent": true, "wifi_direct_agent": true}
        }),
    )
}

async fn settings(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "scheduling_strategy": s.store.scheduling_strategy()?
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateSettings {
    scheduling_strategy: String,
}

async fn update_settings(
    State(s): State<AppState>,
    Json(input): Json<UpdateSettings>,
) -> ApiResult<Json<Value>> {
    let strategy = crate::scheduling::SchedulingStrategy::parse(&input.scheduling_strategy)
        .ok_or_else(|| AppError::bad("调度策略无效"))?;
    let saved = s.store.set_scheduling_strategy(strategy)?;
    Ok(Json(json!({"scheduling_strategy": saved})))
}
/// The printers as lists show them: each with the look of its loaded consumable and pool status.
fn shown(s: &AppState) -> anyhow::Result<Vec<Value>> {
    let loads = s.store.queue_loads()?;
    let list = s.store.printers()?;
    let manual_links = crate::agent::channel_links::list_all_manual_links(&s.store)?;
    let identities = crate::agent::reconcile::list_all_printer_identities(&s.store)?;
    let at = now();
    Ok(list
        .iter()
        .map(|p| {
            let view = crate::supplies::with_pool_status(p, loads.get(&p.id), at);
            crate::agent::channels::enrich_printer_view_with_context(
                s,
                p,
                view,
                &list,
                &manual_links,
                &identities,
            )
        })
        .collect())
}
async fn printers(State(s): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(shown(&s)?))
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreatePrinterInput {
    #[serde(default)]
    name: String,
    #[serde(default)]
    manufacturer: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    adapter: String,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    web_url: Option<String>,
    #[serde(default)]
    media_width_mm: Option<u8>,
    #[serde(default = "default_printer_enabled")]
    enabled: bool,
}

fn default_printer_enabled() -> bool {
    true
}

async fn create_printer(
    State(s): State<AppState>,
    Json(raw): Json<CreatePrinterInput>,
) -> ApiResult<(StatusCode, Json<Printer>)> {
    let adapter = raw.adapter.trim();
    let is_auto = adapter.is_empty() || adapter.eq_ignore_ascii_case("auto");
    let mut input = if is_auto {
        let raw_target = raw
            .address
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| raw.endpoint.trim());
        crate::discovery::resolve_auto_printer(
            &s,
            crate::discovery::AutoPrinterOverrides {
                raw_target,
                name: &raw.name,
                location: &raw.location,
                web_url: raw.web_url,
                media_width_mm: raw.media_width_mm,
                enabled: raw.enabled,
            },
        )
        .await?
    } else {
        PrinterInput {
            name: raw.name,
            manufacturer: raw.manufacturer,
            model: raw.model,
            location: raw.location,
            adapter: raw.adapter,
            endpoint: raw.endpoint,
            web_url: raw.web_url,
            media_width_mm: raw.media_width_mm,
            enabled: raw.enabled,
        }
    };
    s.config
        .printer(&input)
        .map_err(|e| AppError::bad_err("create printer invalid config", e))?;
    input.endpoint = s
        .config
        .endpoint_target(&input.endpoint, &input.adapter)
        .map_err(|e| AppError::bad_err("create printer invalid endpoint", e))?
        .to_string();
    Ok((
        StatusCode::CREATED,
        Json(
            s.store
                .add_printer(input)
                .map_err(|e| AppError::conflict_err("create printer failed", e))?,
        ),
    ))
}
async fn update_printer(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(mut input): Json<PrinterInput>,
) -> ApiResult<Json<Printer>> {
    s.config
        .printer(&input)
        .map_err(|e| AppError::bad_err("update printer invalid config", e))?;
    input.endpoint = s
        .config
        .endpoint_target(&input.endpoint, &input.adapter)
        .map_err(|e| AppError::bad_err("update printer invalid endpoint", e))?
        .to_string();
    Ok(Json(
        s.store
            .replace_printer(&id, input)
            .map_err(|e| AppError::conflict_err("update printer failed", e))?
            .ok_or_else(AppError::missing)?,
    ))
}
async fn delete_printer(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if !s
        .store
        .delete_printer(&id)
        .map_err(|e| AppError::conflict_err("delete printer failed", e))?
    {
        return Err(AppError::missing());
    }
    Ok(StatusCode::NO_CONTENT)
}
async fn probe(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let p = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    // The worker coalesces requests and checks all unsettled jobs without pagination.
    worker::probe(&s, &p)
        .await
        .map_err(|e| AppError::conflict_err("manual probe failed", e))?;
    let current = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    let mut value = serde_json::to_value(&current).map_err(anyhow::Error::from)?;
    value["polling"] =
        serde_json::to_value(s.polling.snapshot_for(&current)).map_err(anyhow::Error::from)?;
    let value = crate::agent::channels::enrich_printer_view(&s, &current, value);
    Ok(Json(value))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateRollMediaKind {
    roll_media_kind: Option<String>,
}

async fn update_printer_roll_kind(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<UpdateRollMediaKind>,
) -> ApiResult<Json<Value>> {
    let printer = s
        .store
        .set_printer_roll_media_kind(&id, input.roll_media_kind.as_deref())
        .map_err(|e| AppError::bad_err("update roll media kind failed", e))?
        .ok_or_else(AppError::missing)?;
    Ok(Json(crate::supplies::with_look(&printer)))
}

async fn jobs(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<JobsQuery>,
) -> ApiResult<Response> {
    json_etag(&headers, &s.store.jobs_filtered(&query)?)
}
async fn audits(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Response> {
    json_etag(&headers, &s.store.audits_filtered(&query)?)
}

async fn create_job(
    State(s): State<AppState>,
    upload: crate::editor_api::UploadPermit,
    Json(input): Json<CreateJob>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    let state = s.clone();
    crate::editor_api::blocking_with_upload(&s, upload, move || {
        let item = prepare_job(&state, input)?;
        let (job, created) = state
            .store
            .enqueue(item.job, &item.payload, &item.key, &item.fingerprint)
            .map_err(|e| AppError::conflict_err("enqueue job failed", e))?
            .ok_or_else(|| AppError::conflict("重复请求与原任务不同"))?;
        Ok((
            if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            Json(job),
        ))
    })
    .await
}

pub(crate) fn prepare_job(
    s: &AppState,
    input: CreateJob,
) -> ApiResult<crate::editor_store::PreparedJob> {
    if input.name.trim().is_empty()
        || input.name.len() > 200
        || input.name.chars().any(char::is_control)
    {
        return Err(AppError::bad("任务名称无效"));
    }
    if !(1..=100).contains(&input.copies) {
        return Err(AppError::bad("份数须在 1 到 100 之间"));
    }
    if !(8..=128).contains(&input.idempotency_key.len())
        || !input
            .idempotency_key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::bad("请求编号格式无效"));
    }
    let payload = STANDARD
        .decode(&input.payload_base64)
        .map_err(|_| AppError::bad("文件编码无效"))?;
    if payload.is_empty() || payload.len() > MAX_PAYLOAD {
        return Err(AppError::bad("文件大小须在 10 MB 以内"));
    }
    let hash = digest_hex(&payload);
    // Serialize the ordered tuple so distinct values cannot collide by concatenation.
    let fingerprint = digest_hex(
        &serde_json::to_vec(&(
            &input.printer_id,
            &input.name,
            &input.document_format,
            input.copies,
            &hash,
        ))
        .map_err(anyhow::Error::from)?,
    );
    if let Some(job) = s
        .store
        .idempotent_job(&input.idempotency_key, &fingerprint)
        .map_err(|e| AppError::conflict_err("idempotent job lookup failed", e))?
    {
        return Ok(crate::editor_store::PreparedJob {
            job,
            payload,
            key: input.idempotency_key,
            fingerprint,
        });
    }
    let p = s
        .store
        .printer(&input.printer_id)?
        .ok_or_else(AppError::missing)?;
    s.config
        .printer(&p.config)
        .map_err(|e| AppError::bad_err("job printer config invalid", e))?;
    validate_document(&p, &input, &payload)?;
    let time = now();
    let job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: input.printer_id,
        name: input.name,
        document_format: input.document_format,
        copies: input.copies,
        status: "queued".into(),
        created_at: time,
        updated_at: time,
        remote_job_id: None,
        detail: None,
        payload_sha256: hash,
        payload_bytes: payload.len(),
        target_fingerprint: p.config.target_fingerprint(),
        recovery: None,
        native: None,
        priority: crate::model::default_priority(),
        queue_order: 0,
        batch_id: None,
    };
    Ok(crate::editor_store::PreparedJob {
        job,
        payload,
        key: input.idempotency_key,
        fingerprint,
    })
}

fn validate_document(p: &Printer, input: &CreateJob, bytes: &[u8]) -> ApiResult<()> {
    match p.config.adapter.as_str() {
        "raw_tcp" => {
            if input.document_format != "application/octet-stream" || input.copies != 1 {
                return Err(AppError::bad("RAW 模式仅支持单份已编码数据"));
            }
            if bytes.starts_with(b"%PDF-") || bytes.starts_with(b"\x89PNG") {
                return Err(AppError::bad("RAW 模式不支持直接上传 PDF 或 PNG"));
            }
        }
        a if crate::models::is_native_adapter(a) => {
            crate::native_dispatch::validate_legacy_native(
                p,
                &input.document_format,
                input.copies,
                bytes,
            )
            .map_err(|e| AppError::bad_err("validate legacy native document failed", e))?;
        }
        "ipp" => {
            if !["application/pdf", "image/png", "image/jpeg"]
                .contains(&input.document_format.as_str())
            {
                return Err(AppError::bad("仅支持 PDF、PNG 或 JPEG 文件"));
            }
            let valid = match input.document_format.as_str() {
                "application/pdf" => bytes.starts_with(b"%PDF-"),
                "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                _ => bytes.starts_with(&[0xff, 0xd8, 0xff]),
            };
            if !valid {
                return Err(AppError::bad("文件内容与所选格式不符"));
            }
        }
        _ => return Err(AppError::bad("不支持该接入方式")),
    }
    Ok(())
}

async fn cancel(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Job>> {
    let job = s.store.job(&id)?.ok_or_else(AppError::missing)?;
    if job.status == "queued" {
        return Ok(Json(
            s.store
                .transition(
                    &id,
                    &["queued"],
                    "canceled",
                    None,
                    "已取消未发送的任务",
                    "job.canceled",
                )?
                .ok_or_else(|| AppError::conflict("任务已开始发送，请刷新"))?,
        ));
    }
    if job.status != "submitted" {
        return Err(AppError::conflict("当前状态无法取消"));
    }
    let p = s
        .store
        .printer(&job.printer_id)?
        .ok_or_else(AppError::missing)?;
    if p.config.adapter != "ipp" {
        return Err(AppError::conflict("该接入方式不支持远程取消"));
    }
    s.config
        .endpoint(&p.config.endpoint, "ipp")
        .map_err(|e| AppError::bad_err("cancel ipp endpoint invalid", e))?;
    let gate = s.device_lock(&p.config.endpoint).await;
    let _hold = gate.lock_owned().await;
    let current = s.store.job(&id)?.ok_or_else(AppError::missing)?;
    let current_printer = s.store.printer(&p.id)?.ok_or_else(AppError::missing)?;
    if current.status != "submitted"
        || current.target_fingerprint != current_printer.config.target_fingerprint()
        || p.config.target_fingerprint() != current_printer.config.target_fingerprint()
    {
        return Err(AppError::conflict("任务或设备状态已变化，请刷新"));
    }
    let remote = current
        .remote_job_id
        .ok_or_else(|| AppError::conflict("缺少设备任务编号"))?;
    // Reserve cancellation before network I/O; polling may still report completion.
    s.store
        .transition(
            &id,
            &["submitted"],
            "cancel_requested",
            None,
            "已提交取消请求，等待设备确认",
            "job.cancel_requested",
        )?
        .ok_or_else(|| AppError::conflict("任务状态已变化"))?;
    if let Err(e) = s.ipp.cancel(&p.config.endpoint, remote).await {
        let short = crate::error::log_user_message(&format!("ipp cancel failed ({id})"), &e);
        s.store.transition(
            &id,
            &["cancel_requested"],
            "submitted",
            None,
            &format!("取消未确认：{short}"),
            "job.cancel_unconfirmed",
        )?;
    }
    Ok(Json(s.store.job(&id)?.ok_or_else(AppError::missing)?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolution {
    outcome: String,
    note: String,
}
async fn resolve(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<Resolution>,
) -> ApiResult<Json<Job>> {
    if !["completed", "failed"].contains(&input.outcome.as_str())
        || input.note.trim().len() < 3
        || input.note.len() > 500
        || input.note.chars().any(char::is_control)
    {
        return Err(AppError::bad("请选择结果并填写 3 到 500 字说明"));
    }
    let job = s
        .store
        .transition(
            &id,
            &["needs_review", "submitted_unconfirmed"],
            &input.outcome,
            None,
            &format!("人工确认：{}", input.note),
            "job.manual_resolution",
        )?
        .ok_or_else(|| AppError::conflict("仅待核对任务可人工确认"))?;
    Ok(Json(job))
}

#[cfg(test)]
#[path = "api_tests.rs"]
mod tests;
