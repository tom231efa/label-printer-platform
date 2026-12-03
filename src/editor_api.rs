use crate::{
    AppState,
    api::prepare_job,
    barcodes, data_import,
    editor_store::{EditorKindFilter, ResourceKind},
    editor_store_color::EditorKind,
    error::{ApiResult, AppError},
    imaging::{self, ImageSettings},
    label_types,
    model::{CreateJob, digest_hex},
    pdf_export,
};
use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::OwnedSemaphorePermit;

fn cached_label_types() -> &'static crate::web_assets::CachedJson {
    static CACHE: OnceLock<crate::web_assets::CachedJson> = OnceLock::new();
    CACHE.get_or_init(|| crate::web_assets::CachedJson::from_value(&label_types::catalog()))
}

fn cached_barcodes() -> &'static crate::web_assets::CachedJson {
    static CACHE: OnceLock<crate::web_assets::CachedJson> = OnceLock::new();
    CACHE.get_or_init(|| crate::web_assets::CachedJson::from_value(&barcodes::catalog()))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/label-types",
            get(|headers: HeaderMap| async move { cached_label_types().response(&headers) }),
        )
        .route("/printers/{id}/media", get(media))
        .route(
            "/barcodes",
            get(|headers: HeaderMap| async move { cached_barcodes().response(&headers) })
                .post(barcode),
        )
}

pub fn heavy_routes() -> Router<AppState> {
    Router::new()
        .route("/images/monochrome", post(monochrome))
        .route("/data/import", post(import_data))
        .route("/data/export-xlsx", post(export_xlsx))
        .route("/data/export-csv", post(export_csv))
        .route("/labels/identify", post(identify))
        .route("/barcodes/decode", post(decode_barcode))
        .route("/templates", get(templates).post(save_template))
        .route(
            "/templates/{id}",
            get(template).put(update_template).delete(delete_template),
        )
        .route("/datasets", get(datasets).post(save_dataset))
        .route(
            "/datasets/{id}",
            get(dataset).put(update_dataset).delete(delete_dataset),
        )
        .route("/jobs/batch", post(batch))
}

/// Color-capable heavy routes that share the 56 MiB body cap for 40 MiB base64 PNG payloads (D4).
pub fn color_heavy_routes() -> Router<AppState> {
    Router::new().route("/export/pdf", post(export_pdf))
}

#[derive(Clone)]
struct SharedUploadPermit(Arc<Mutex<Option<OwnedSemaphorePermit>>>);

pub(crate) struct UploadPermit(Option<OwnedSemaphorePermit>);

impl FromRequestParts<AppState> for UploadPermit {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let permit = parts
            .extensions
            .get::<SharedUploadPermit>()
            .and_then(|shared| shared.0.lock().ok().and_then(|mut guard| guard.take()));
        Ok(Self(permit))
    }
}

fn busy_response() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, "2")],
        Json(json!({"error": "处理繁忙，请稍后重试"})),
    )
        .into_response()
}

/// Bounds concurrent heavy request-body reads after authentication and before body extraction.
pub(crate) async fn limit_heavy_upload(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if !matches!(*request.method(), Method::POST | Method::PUT) {
        return next.run(request).await;
    }
    let Ok(upload_permit) = state.uploads.clone().try_acquire_owned() else {
        return busy_response();
    };
    if state.processing.available_permits() == 0 {
        return busy_response();
    }
    request
        .extensions_mut()
        .insert(SharedUploadPermit(Arc::new(Mutex::new(Some(
            upload_permit,
        )))));
    next.run(request).await
}

pub(crate) async fn blocking<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    blocking_with_upload(state, UploadPermit(None), work).await
}

pub(crate) async fn blocking_with_upload<T: Send + 'static>(
    state: &AppState,
    upload: UploadPermit,
    work: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    let permit = state
        .processing
        .clone()
        .try_acquire_owned()
        .map_err(|_| AppError(StatusCode::TOO_MANY_REQUESTS, "处理繁忙，请稍后重试".into()))?;
    // Move admission into the worker so disconnecting a caller cannot bypass CPU/upload limits.
    let upload_permit = upload.0;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _upload = upload_permit;
        work()
    })
    .await
    .map_err(|_| {
        AppError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "处理失败，请检查文件".into(),
        )
    })?
}

fn decode_source(value: &str) -> ApiResult<Vec<u8>> {
    if value.len() > 28 * 1024 * 1024 {
        return Err(AppError::bad("文件超过大小限制"));
    }
    let bytes = STANDARD
        .decode(value)
        .map_err(|_| AppError::bad("文件数据无效"))?;
    if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
        return Err(AppError::bad("文件大小须在 20 MB 以内"));
    }
    Ok(bytes)
}
fn bad(error: impl std::fmt::Display) -> AppError {
    AppError::bad(error.to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageInput {
    payload_base64: String,
    #[serde(default)]
    settings: ImageSettings,
}
async fn monochrome(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<ImageInput>,
) -> ApiResult<Json<Value>> {
    blocking_with_upload(&s, upload, move || {
        let result =
            imaging::convert(&decode_source(&input.payload_base64)?, &input.settings).map_err(bad)?;
        Ok(Json(json!({"png_base64":STANDARD.encode(result.png),"width":result.width,"height":result.height,
            "threshold_used":result.threshold_used,"black_ratio":result.black_ratio,"elapsed_ms":result.elapsed_ms,"warnings":result.warnings})))
    }).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportInput {
    filename: String,
    payload_base64: String,
    sheet: Option<String>,
    #[serde(default = "first_row")]
    header_row: usize,
    delimiter: Option<char>,
    #[serde(default = "utf8")]
    encoding: String,
}
fn first_row() -> usize {
    1
}
fn utf8() -> String {
    "utf-8".into()
}
async fn import_data(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<ImportInput>,
) -> ApiResult<Json<Value>> {
    blocking_with_upload(&s, upload, move || {
        let data = data_import::inspect_import(
            &decode_source(&input.payload_base64)?,
            &input.filename,
            input.sheet.as_deref(),
            input.header_row,
            input.delimiter,
            &input.encoding,
        )
        .map_err(bad)?;
        Ok(Json(serde_json::to_value(data).map_err(bad)?))
    })
    .await
}

async fn export_xlsx(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<crate::data_export::ExportData>,
) -> ApiResult<Json<Value>> {
    blocking_with_upload(&s, upload, move || {
        let (rows, columns) = (input.rows.len(), input.columns.len());
        let bytes = crate::data_export::xlsx(&input).map_err(bad)?;
        Ok(Json(
            json!({"xlsx_base64":STANDARD.encode(bytes),"rows":rows,"columns":columns}),
        ))
    })
    .await
}

async fn export_csv(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<crate::data_export::ExportCsvData>,
) -> ApiResult<Json<Value>> {
    blocking_with_upload(&s, upload, move || {
        let (rows, columns) = (input.rows.len(), input.columns.len());
        let bytes = crate::data_export::csv(&input).map_err(bad)?;
        Ok(Json(
            json!({"csv_base64":STANDARD.encode(bytes),"rows":rows,"columns":columns}),
        ))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdentifyInput {
    filename: String,
    payload_base64: String,
}
async fn identify(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<IdentifyInput>,
) -> ApiResult<Json<Value>> {
    blocking_with_upload(&s, upload, move || {
        Ok(Json(
            crate::label_import::identify(&input.filename, &decode_source(&input.payload_base64)?)
                .map_err(bad)?,
        ))
    })
    .await
}
async fn media(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(label_types::media(
        &s.store.printer(&id)?.ok_or_else(AppError::missing)?,
    )))
}
async fn barcode(
    State(s): State<AppState>,
    Json(input): Json<barcodes::BarcodeInput>,
) -> ApiResult<Json<Value>> {
    blocking(&s, move || {
        let result = barcodes::generate_detailed(&input).map_err(bad)?;
        Ok(Json(json!({
            "png_base64": STANDARD.encode(result.png),
            "width": result.width,
            "height": result.height,
            "effective_scale": result.effective_scale,
            "effective_height": result.effective_height,
            "hri_text": result.hri_text,
            "warnings": result.warnings,
        })))
    })
    .await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    payload_base64: String,
}
async fn decode_barcode(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<Payload>,
) -> ApiResult<Json<Value>> {
    blocking_with_upload(&s, upload, move || {
        Ok(Json(
            barcodes::decode(&decode_source(&input.payload_base64)?).map_err(bad)?,
        ))
    })
    .await
}
async fn export_pdf(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<pdf_export::PdfInput>,
) -> ApiResult<Json<Value>> {
    blocking_with_upload(&s, upload, move || {
        let pages = input.pages.len();
        let pdf = pdf_export::export(&input).map_err(bad)?;
        Ok(Json(
            json!({"pdf_base64":STANDARD.encode(pdf),"pages":pages}),
        ))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateInput {
    name: String,
    document: Value,
    revision: Option<i64>,
    #[serde(default)]
    editor_kind: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DatasetInput {
    name: String,
    data: Value,
    revision: Option<i64>,
}
#[derive(Deserialize, Default)]
struct EditorKindQuery {
    #[serde(default)]
    editor_kind: Option<String>,
}
#[derive(Deserialize)]
struct Revision {
    revision: i64,
    #[serde(default)]
    editor_kind: Option<String>,
}
async fn templates(
    State(s): State<AppState>,
    Query(query): Query<EditorKindQuery>,
) -> ApiResult<Json<Vec<Value>>> {
    let filter = EditorKindFilter::resolve(query.editor_kind.as_deref()).map_err(bad)?;
    Ok(Json(
        s.store
            .resources_by_filter(ResourceKind::Template, filter)?,
    ))
}
async fn datasets(State(s): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(s.store.resources(ResourceKind::Dataset)?))
}
async fn template(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<EditorKindQuery>,
) -> ApiResult<Json<Value>> {
    let filter = EditorKindFilter::resolve(query.editor_kind.as_deref()).map_err(bad)?;
    Ok(Json(
        s.store
            .resource_by_filter(ResourceKind::Template, &id, filter)?
            .ok_or_else(AppError::missing)?,
    ))
}
async fn dataset(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(
        s.store
            .resource(ResourceKind::Dataset, &id)?
            .ok_or_else(AppError::missing)?,
    ))
}

#[allow(clippy::too_many_arguments)]
async fn save_resource(
    s: AppState,
    upload: UploadPermit,
    kind: ResourceKind,
    editor_kind: EditorKind,
    id: Option<String>,
    name: String,
    data: Value,
    revision: Option<i64>,
) -> ApiResult<Json<Value>> {
    let store = s.store.clone();
    blocking_with_upload(&s, upload, move || {
        Ok(Json(
            store
                .save_resource_for_editor(kind, editor_kind, id.as_deref(), &name, data, revision)
                .map_err(|e| AppError::conflict(e.to_string()))?,
        ))
    })
    .await
}
async fn save_template(
    State(s): State<AppState>,
    Query(query): Query<EditorKindQuery>,
    upload: UploadPermit,
    Json(input): Json<TemplateInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let editor_kind =
        EditorKind::resolve(query.editor_kind.as_deref(), input.editor_kind.as_deref())
            .map_err(bad)?;
    Ok((
        StatusCode::CREATED,
        save_resource(
            s,
            upload,
            ResourceKind::Template,
            editor_kind,
            None,
            input.name,
            input.document,
            None,
        )
        .await?,
    ))
}
async fn update_template(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<EditorKindQuery>,
    upload: UploadPermit,
    Json(input): Json<TemplateInput>,
) -> ApiResult<Json<Value>> {
    let editor_kind =
        EditorKind::resolve(query.editor_kind.as_deref(), input.editor_kind.as_deref())
            .map_err(bad)?;
    save_resource(
        s,
        upload,
        ResourceKind::Template,
        editor_kind,
        Some(id),
        input.name,
        input.document,
        input.revision,
    )
    .await
}
async fn save_dataset(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<DatasetInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        save_resource(
            s,
            upload,
            ResourceKind::Dataset,
            EditorKind::Mono,
            None,
            input.name,
            input.data,
            None,
        )
        .await?,
    ))
}
async fn update_dataset(
    State(s): State<AppState>,
    Path(id): Path<String>,
    upload: UploadPermit,
    Json(input): Json<DatasetInput>,
) -> ApiResult<Json<Value>> {
    save_resource(
        s,
        upload,
        ResourceKind::Dataset,
        EditorKind::Mono,
        Some(id),
        input.name,
        input.data,
        input.revision,
    )
    .await
}
async fn delete_template(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(rev): Query<Revision>,
) -> ApiResult<StatusCode> {
    let editor_kind = EditorKind::resolve(rev.editor_kind.as_deref(), None).map_err(bad)?;
    if !s.store.delete_resource_for_editor(
        ResourceKind::Template,
        editor_kind,
        &id,
        rev.revision,
    )? {
        return Err(AppError::conflict("内容已变更或删除，请刷新"));
    }
    Ok(StatusCode::NO_CONTENT)
}
async fn delete_dataset(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(rev): Query<Revision>,
) -> ApiResult<StatusCode> {
    if !s
        .store
        .delete_resource(ResourceKind::Dataset, &id, rev.revision)?
    {
        return Err(AppError::conflict("内容已变更或删除，请刷新"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchInput {
    batch_id: String,
    jobs: Vec<CreateJob>,
}
async fn batch(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<BatchInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    if !(8..=100).contains(&input.batch_id.len())
        || !input
            .batch_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::bad("批次编号无效"));
    }
    if input.jobs.is_empty() || input.jobs.len() > 100 {
        return Err(AppError::bad("每批须包含 1–100 个任务"));
    }
    let state = s.clone();
    blocking_with_upload(&s, upload, move || {
        let fingerprint = digest_hex(&serde_json::to_vec(&input.jobs).map_err(bad)?);
        let mut prepared = Vec::new();
        let mut total = 0;
        for job in input.jobs {
            let item = prepare_job(&state, job)?;
            total += item.payload.len();
            if total > 20 * 1024 * 1024 {
                return Err(AppError::bad("批次总大小超过 20 MB"));
            }
            prepared.push(item);
        }
        let (jobs, created) = state
            .store
            .enqueue_batch(&input.batch_id, &fingerprint, prepared)
            .map_err(|e| AppError::conflict(e.to_string()))?;
        Ok((
            if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            Json(json!({"jobs":jobs,"created":created})),
        ))
    })
    .await
}
